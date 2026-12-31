//! Import LangGraph builder code (Python) into the editor's [`Graph`].
//!
//! The importer never runs the code. It reads the source with the small parser in
//! [`crate::pysrc`] and recognises the `StateGraph` builder API:
//!
//! * `add_node`, `add_sequence`
//! * `add_edge` (single edges and `[a, b] -> c` joins), `set_entry_point`, `set_finish_point`
//! * `add_conditional_edges` / `set_conditional_entry_point`, with a dict, a list or no
//!   path map (destinations are then read from `Literal[...]` return annotations or from
//!   the router's `return` statements)
//! * run-time routing hints: `Command[Literal[...]]` annotations, `Command(goto=...)`,
//!   `Send(...)` and `add_node(..., destinations=...)`, imported as dashed *dynamic* edges
//!
//! Builders may live at module level, inside a function, or on `self`, and may be written as
//! chained calls. String constants (`AGENT = "agent"`) are resolved.
//!
//! Alongside the graph it records a [`Provenance`]: where the wiring statements live in the
//! source, so Export can patch the original file instead of regenerating (and losing) it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::model::{Edge, EdgeKind, Graph, Kind, NodeId, Rule};
use crate::pysrc::{self, find_top_op, matching_close, parse_expr, raw_text, Expr, Line, Tok, Token};

#[derive(Clone, Debug)]
pub struct NodeSrc {
    /// The original text between the parentheses of `add_node(...)`, kept verbatim.
    pub args: String,
}

#[derive(Clone, Debug)]
pub struct RouterSrc {
    /// How the router was referenced in the source (`route`, `self.route`, `tools_condition`).
    pub callable: String,
    /// Byte span of the router's `def` (with decorators), if it is defined in the file.
    pub def_span: Option<Range<usize>>,
    /// The rules as imported, to detect later edits.
    pub rules: Vec<Rule>,
    /// Whether the call had an explicit `path_map` (kept off when it didn't and nothing changed).
    pub had_map: bool,
    /// The router reads its state as `state.k`: a Pydantic model or a dataclass, for which `state["k"]` fails.
    pub attributes: bool,
}

/// Which nodes pause, as `compile()` of the imported source says it.
pub fn breakpoints_of(g: &Graph) -> Vec<(NodeId, bool, bool)> {
    let mut v: Vec<_> = g.nodes.iter().filter(|n| n.cfg.pause_before || n.cfg.pause_after).map(|n| (n.id, n.cfg.pause_before, n.cfg.pause_after)).collect();
    v.sort_by_key(|x| x.0);
    v
}

#[derive(Clone, Debug)]
pub struct Provenance {
    /// The breakpoints read from `compile()`; a patch keeps that call, so a changed set blocks patching.
    pub breakpoints: Vec<(NodeId, bool, bool)>,
    pub path: Option<PathBuf>,
    pub source: String,
    /// Receiver expression of the builder calls (`builder`, `self.graph`).
    pub builder: String,
    /// State schema class name.
    pub state_name: String,
    /// Logical-line spans of the builder wiring statements.
    pub wiring: Vec<Range<usize>>,
    /// Indentation of the wiring statements.
    pub indent: String,
    /// Where new function definitions can be inserted (start of a top-level statement).
    pub defs_at: usize,
    /// Why the source cannot be patched in place, if so.
    pub blocker: Option<String>,
    pub nodes: HashMap<NodeId, NodeSrc>,
    pub routers: HashMap<NodeId, RouterSrc>,
    /// Whether the file refers to `START` / `END` (otherwise the strings are written).
    pub uses_start: bool,
    pub uses_end: bool,
    /// Whether the graph is created at module level (so code can be appended after it).
    pub module_level: bool,
}

/// The file of an import that has no [`Provenance`] because there is no builder to patch (the Functional API), kept so
/// that an unedited workflow can be exported as a copy of it.
#[derive(Debug)]
pub struct Original {
    pub path: Option<PathBuf>,
    pub source: String,
}

pub struct Imported {
    pub graph: Graph,
    pub name: String,
    pub workspace: Option<String>,
    pub warnings: Vec<String>,
}

const WIRING: [&str; 7] = [
    "add_node",
    "add_edge",
    "add_conditional_edges",
    "set_entry_point",
    "set_finish_point",
    "set_conditional_entry_point",
    "add_sequence",
];
const CTORS: [&str; 3] = ["StateGraph", "MessageGraph", "Graph"];
const START_KEY: &str = "__start__";
const END_KEY: &str = "__end__";

// ---------------------------------------------------------------------------------------------
// Source analysis
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct DefInfo {
    /// Line index of the `def` itself.
    line: usize,
    /// Line index of the `def` or `class` it is directly inside; `None` at module level.
    owner: Option<usize>,
    /// Span including decorators and the whole body.
    span: Range<usize>,
    /// Line indexes of the body.
    body: Range<usize>,
    docstring: Option<String>,
    ret: Option<Expr>,
    /// Name of the first non-self parameter.
    param: String,
}

/// What the object in front of a method name is.
enum Receiver {
    /// A class of this file, or an object of it (the line index of the `class`).
    Class(usize),
    /// Something imported: its methods are not in this file.
    Elsewhere,
    Unknown,
}

struct Cx<'a> {
    src: &'a str,
    lines: Vec<Line>,
    def_scope: Vec<Option<usize>>,
    class_scope: Vec<Option<usize>>,
    consts: HashMap<String, String>,
    defs: HashMap<String, Vec<DefInfo>>,
}

#[derive(Clone)]
struct Link {
    method: String,
    args: Vec<Expr>,
    kwargs: Vec<(String, Expr)>,
    args_span: Range<usize>,
}

enum Stmt {
    Assign { target: String, value: Expr },
    Value(Expr),
}

fn line_no(src: &str, pos: usize) -> usize {
    src[..pos.min(src.len())].bytes().filter(|b| *b == b'\n').count() + 1
}

fn is_def_header(l: &Line) -> Option<usize> {
    match (l.toks.first().map(|t| &t.tok), l.toks.get(1).map(|t| &t.tok)) {
        (Some(Tok::Name(a)), _) if a == "def" => Some(0),
        (Some(Tok::Name(a)), Some(Tok::Name(b))) if a == "async" && b == "def" => Some(1),
        _ => None,
    }
}

impl<'a> Cx<'a> {
    fn new(src: &'a str) -> Self {
        let toks = pysrc::lex(src);
        let lines = pysrc::logical_lines(src, &toks);
        let mut cx = Cx {
            src,
            lines,
            def_scope: vec![],
            class_scope: vec![],
            consts: HashMap::new(),
            defs: HashMap::new(),
        };
        cx.compute_scopes();
        cx.collect_defs();
        cx.collect_consts();
        cx
    }

    fn compute_scopes(&mut self) {
        let mut stack: Vec<(usize, bool, usize)> = vec![];
        for (i, l) in self.lines.iter().enumerate() {
            while let Some(&(ind, _, _)) = stack.last() {
                if l.indent <= ind {
                    stack.pop();
                } else {
                    break;
                }
            }
            self.def_scope.push(stack.iter().rev().find(|s| s.1).map(|s| s.2));
            self.class_scope.push(stack.iter().rev().find(|s| !s.1).map(|s| s.2));
            if is_def_header(l).is_some() {
                stack.push((l.indent, true, i));
            } else if l.first_name() == Some("class") {
                stack.push((l.indent, false, i));
            }
        }
    }

    fn collect_defs(&mut self) {
        let mut found: Vec<(String, DefInfo)> = vec![];
        for (i, l) in self.lines.iter().enumerate() {
            let Some(k) = is_def_header(l) else { continue };
            let Some(Tok::Name(name)) = l.toks.get(k + 1).map(|t| &t.tok) else { continue };
            let open = k + 2;
            if !matches!(l.toks.get(open).map(|t| &t.tok), Some(Tok::Op("("))) {
                continue;
            }
            let close = matching_close(&l.toks, open).unwrap_or(l.toks.len().saturating_sub(1));

            // first non-self parameter
            let mut param = String::new();
            let mut depth = 0i32;
            let mut prev_sep = true;
            for t in &l.toks[(open + 1).min(close)..close] {
                match &t.tok {
                    Tok::Op("(" | "[" | "{") => depth += 1,
                    Tok::Op(")" | "]" | "}") => depth -= 1,
                    Tok::Op(",") if depth == 0 => {
                        prev_sep = true;
                        continue;
                    }
                    Tok::Name(n) if depth == 0 && prev_sep && n != "self" && n != "cls" => {
                        param = n.clone();
                        break;
                    }
                    _ => {}
                }
                prev_sep = false;
            }

            // return annotation
            let mut ret = None;
            if matches!(l.toks.get(close + 1).map(|t| &t.tok), Some(Tok::Op("->"))) {
                let rest = &l.toks[(close + 2).min(l.toks.len())..];
                let end = find_top_op(rest, ":").unwrap_or(rest.len());
                ret = parse_expr(self.src, &rest[..end]);
            }

            // body
            let mut end = i + 1;
            while end < self.lines.len() && self.lines[end].indent > l.indent {
                end += 1;
            }
            let docstring = self.lines.get(i + 1).filter(|_| end > i + 1).and_then(|b| {
                if b.toks.len() == 1 {
                    if let Tok::Str(s) = &b.toks[0].tok {
                        return Some(s.clone());
                    }
                }
                None
            });
            let mut start_byte = l.span.start;
            let mut d = i;
            while d > 0 && self.lines[d - 1].indent == l.indent && matches!(self.lines[d - 1].toks.first().map(|t| &t.tok), Some(Tok::Op("@"))) {
                d -= 1;
                start_byte = self.lines[d].span.start;
            }
            let end_byte = self.lines[end - 1].span.end;
            found.push((
                name.clone(),
                DefInfo {
                    line: i,
                    owner: self.owner(i),
                    span: start_byte..end_byte,
                    body: (i + 1)..end,
                    docstring,
                    ret,
                    param,
                },
            ));
        }
        for (n, d) in found {
            self.defs.entry(n).or_default().push(d);
        }
    }

    fn collect_consts(&mut self) {
        for i in 0..self.lines.len() {
            if let Some(Stmt::Assign { target, value: Expr::Str(s) }) = parse_stmt(self.src, &self.lines[i]) {
                if !target.contains('.') && !target.contains('[') {
                    self.consts.entry(target).or_insert(s);
                }
            }
        }
    }

    /// The `def` or `class` a line is directly inside, by its line index; `None` at module level.
    fn owner(&self, line: usize) -> Option<usize> {
        self.def_scope[line].max(self.class_scope[line])
    }

    fn is_class(&self, line: usize) -> bool {
        self.lines[line].first_name() == Some("class")
    }

    /// The function an expression on line `at` refers to, looked up as Python would: several functions of a file can share
    /// a name (a method, an inner function of a helper). `None` when it is not in this file or cannot be told.
    fn find_def(&self, e: &Expr, at: usize) -> Option<&DefInfo> {
        match e {
            Expr::Name(n) => self.function(n, at),
            Expr::Attr(of, n) => self.method(of, n, at),
            _ => None,
        }
    }

    /// A plain name: the functions around the line from the inside out, then the module. The names of a class are seen only
    /// by the lines directly in it.
    fn function(&self, name: &str, at: usize) -> Option<&DefInfo> {
        let defs = self.defs.get(name)?;
        let mut scope = self.owner(at);
        // in the line's own scope a later `def` does not exist yet
        if let Some(d) = defs.iter().rfind(|d| d.owner == scope && d.line < at) {
            return Some(d);
        }
        loop {
            if !scope.is_some_and(|s| self.is_class(s)) {
                if let Some(d) = defs.iter().rfind(|d| d.owner == scope) {
                    return Some(d);
                }
            }
            scope = self.owner(scope?);
        }
    }

    /// `of.name`: a method of the class `of` is, or is an object of.
    fn method(&self, of: &Expr, name: &str, at: usize) -> Option<&DefInfo> {
        let methods: Vec<&DefInfo> = self.defs.get(name)?.iter().filter(|d| d.owner.is_some_and(|o| self.is_class(o))).collect();
        let in_family = |class: usize| self.family(class).into_iter().find_map(|c| methods.iter().rfind(|d| d.owner == Some(c)).copied());
        if matches!(of, Expr::Name(n) if n == "self" || n == "cls") {
            let class = self.class_scope[at]?;
            // else a method that only a class derived from this one has
            return in_family(class).or_else(|| methods.iter().find(|d| d.owner.is_some_and(|o| self.family(o).contains(&class))).copied());
        }
        match self.class_of(of, at) {
            Receiver::Class(c) => in_family(c),
            Receiver::Elsewhere => None,
            Receiver::Unknown => (methods.len() == 1).then(|| methods[0]),
        }
    }

    fn class_of(&self, of: &Expr, at: usize) -> Receiver {
        // `Nodes(..)`: an object of a class of this file, of an imported one, or what a function of this file returns
        let made = |e: &Expr| match e {
            Expr::Call { func, .. } => match func.as_ref() {
                Expr::Name(n) => match self.class_named(n) {
                    Some(c) => Receiver::Class(c),
                    None if self.imported(n) => Receiver::Elsewhere,
                    None => Receiver::Unknown,
                },
                f if f.dotted().is_some_and(|d| self.imported(d.split('.').next().unwrap_or(""))) => Receiver::Elsewhere,
                _ => Receiver::Unknown,
            },
            _ => Receiver::Unknown,
        };
        let Some(path) = of.dotted() else { return made(of) };
        if let Some(c) = self.class_named(&path) {
            return Receiver::Class(c);
        }
        let assigned = |i: usize| match parse_stmt(self.src, &self.lines[i]) {
            Some(Stmt::Assign { target, value }) if target == path => Some(value),
            _ => None,
        };
        // the nearest assignment above the line, else the first one below it
        if let Some(value) = (0..at).rev().find_map(assigned).or_else(|| (at..self.lines.len()).find_map(assigned)) {
            return made(&value);
        }
        if self.imported(path.split('.').next().unwrap_or("")) {
            return Receiver::Elsewhere;
        }
        Receiver::Unknown
    }

    fn class_named(&self, name: &str) -> Option<usize> {
        (0..self.lines.len()).find(|&i| self.is_class(i) && matches!(self.lines[i].toks.get(1).map(|t| &t.tok), Some(Tok::Name(n)) if n == name))
    }

    /// A class and the classes of this file it is derived from, nearest first.
    fn family(&self, class: usize) -> Vec<usize> {
        let mut out = vec![class];
        let mut k = 0;
        while k < out.len() {
            for t in self.lines[out[k]].toks.iter().skip(2) {
                let Tok::Name(n) = &t.tok else { continue };
                if let Some(c) = self.class_named(n).filter(|c| !out.contains(c)) {
                    out.push(c);
                }
            }
            k += 1;
        }
        out
    }

    /// Whether an `import` line of the file brings in this name.
    fn imported(&self, name: &str) -> bool {
        self.lines.iter().filter(|l| matches!(l.first_name(), Some("import" | "from"))).any(|l| {
            let names = l.toks.iter().skip_while(|t| !matches!(&t.tok, Tok::Name(n) if n == "import"));
            names.skip(1).any(|t| matches!(&t.tok, Tok::Name(n) if n == name))
        })
    }

    fn resolve_str(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Str(s) => Some(s.clone()),
            Expr::Name(n) => {
                if let Some(v) = self.consts.get(n) {
                    Some(v.clone())
                } else {
                    match n.as_str() {
                        "START" => Some(START_KEY.into()),
                        "END" => Some(END_KEY.into()),
                        "True" | "False" => Some(n.clone()),
                        _ => None,
                    }
                }
            }
            Expr::Attr(_, a) if a == "START" => Some(START_KEY.into()),
            Expr::Attr(_, a) if a == "END" => Some(END_KEY.into()),
            Expr::Num(n) => Some(n.clone()),
            _ => None,
        }
    }

    fn scope_of(&self, receiver: &str, line: usize) -> Option<usize> {
        if receiver.contains('.') {
            self.class_scope[line]
        } else {
            self.def_scope[line]
        }
    }
}

fn parse_stmt(src: &str, l: &Line) -> Option<Stmt> {
    let t = &l.toks;
    let first = t.first()?;
    match &first.tok {
        Tok::Name(n)
            if matches!(
                n.as_str(),
                "def" | "class" | "import" | "from" | "if" | "elif" | "else" | "for" | "while" | "with" | "try" | "except" | "finally" | "pass" | "raise" | "assert" | "del" | "global" | "nonlocal" | "async" | "break" | "continue" | "match" | "case" | "yield" | "lambda"
            ) =>
        {
            return None
        }
        Tok::Op("@") => return None,
        Tok::Name(n) if n == "return" => return parse_expr(src, &t[1..]).map(Stmt::Value),
        _ => {}
    }
    if let Some(eq) = find_top_op(t, "=") {
        let mut lhs = &t[..eq];
        if let Some(c) = find_top_op(lhs, ":") {
            lhs = &lhs[..c];
        }
        if lhs.is_empty() || find_top_op(lhs, ",").is_some() {
            return None;
        }
        let target = raw_text(src, lhs);
        let mut last = eq;
        while let Some(k) = find_top_op(&t[last + 1..], "=") {
            last = last + 1 + k;
        }
        let value = parse_expr(src, &t[last + 1..])?;
        return Some(Stmt::Assign { target, value });
    }
    if t.iter().any(|x| matches!(x.tok, Tok::Op("+=" | "-=" | "*=" | "/=" | "|=" | "&=" | "%=" | "//=" | "**=" | ">>=" | "<<=" | "^=" | "@="))) {
        return None;
    }
    parse_expr(src, t).map(Stmt::Value)
}

/// The bindings of each pass when the line sits directly in `for a in [..]:` (or `for a, b in [(..), ..]:`) over a
/// literal list of strings and names, written in place or assigned to a name in the file.
fn loop_rows(cx: &Cx, src: &str, li: usize) -> Option<Vec<Vec<(String, Expr)>>> {
    let indent = cx.lines[li].indent;
    let header = cx.lines[..li].iter().rev().find(|l| l.indent < indent)?;
    let t = &header.toks;
    if header.first_name() != Some("for") || !matches!(t.last().map(|x| &x.tok), Some(Tok::Op(":"))) {
        return None;
    }
    let at = t.iter().position(|x| matches!(&x.tok, Tok::Name(n) if n == "in"))?;
    let names: Vec<String> = t[1..at].iter().filter_map(|x| if let Tok::Name(n) = &x.tok { Some(n.clone()) } else { None }).collect();
    let mut over = parse_expr(src, &t[at + 1..t.len() - 1])?;
    if let Expr::Name(list) = &over {
        over = cx.lines.iter().find_map(|l| match parse_stmt(src, l) {
            Some(Stmt::Assign { target, value }) if target == *list => Some(value),
            _ => None,
        })?;
    }
    let (Expr::List(items) | Expr::Tuple(items)) = over else { return None };
    let literal = |e: &Expr| matches!(e, Expr::Str(_) | Expr::Name(_) | Expr::Attr(..));
    items
        .into_iter()
        .map(|item| match item {
            Expr::Tuple(parts) if parts.len() == names.len() && names.len() > 1 && parts.iter().all(literal) => Some(names.iter().cloned().zip(parts).collect()),
            one if names.len() == 1 && literal(&one) => Some(vec![(names[0].clone(), one)]),
            _ => None,
        })
        .collect()
}

/// `l` with the loop's names replaced; its argument span is emptied, since the source text no longer says it.
fn bind_link(l: &Link, row: &[(String, Expr)]) -> Link {
    fn bind(e: &Expr, row: &[(String, Expr)]) -> Expr {
        let all = |v: &[Expr]| v.iter().map(|x| bind(x, row)).collect::<Vec<_>>();
        match e {
            Expr::Name(n) => row.iter().find(|(k, _)| k == n).map_or_else(|| e.clone(), |(_, v)| v.clone()),
            Expr::List(v) => Expr::List(all(v)),
            Expr::Tuple(v) => Expr::Tuple(all(v)),
            Expr::Dict(v) => Expr::Dict(v.iter().map(|(k, x)| (bind(k, row), bind(x, row))).collect()),
            _ => e.clone(),
        }
    }
    Link {
        method: l.method.clone(),
        args: l.args.iter().map(|a| bind(a, row)).collect(),
        kwargs: l.kwargs.iter().map(|(k, v)| (k.clone(), bind(v, row))).collect(),
        args_span: 0..0,
    }
}

/// Peel `root.m1(...).m2(...)` into `(root, [m1, m2])`.
fn flatten_chain(e: &Expr) -> (Expr, Vec<Link>) {
    let mut links = vec![];
    let mut cur = e;
    while let Expr::Call { func, args, kwargs, args_span } = cur {
        match &**func {
            Expr::Attr(inner, method) => {
                links.push(Link {
                    method: method.clone(),
                    args: args.clone(),
                    kwargs: kwargs.clone(),
                    args_span: args_span.clone(),
                });
                cur = &**inner;
            }
            _ => break,
        }
    }
    links.reverse();
    (cur.clone(), links)
}

fn ctor_state_arg(root: &Expr) -> Option<Option<String>> {
    if let Expr::Call { func, args, kwargs, .. } = root {
        if func.last_name().is_some_and(|n| CTORS.contains(&n)) {
            let a = args
                .first()
                .or_else(|| kwargs.iter().find(|(k, _)| k == "state_schema").map(|(_, v)| v))
                .and_then(|e| e.last_name().map(str::to_string));
            return Some(a);
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Naming and heuristics
// ---------------------------------------------------------------------------------------------

pub fn humanize(key: &str) -> String {
    // Split on separators and on lower->Upper camel-case boundaries.
    let mut words: Vec<String> = vec![];
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in key.chars() {
        if matches!(c, '_' | '-' | '.' | ' ') {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        cur.push(c);
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    if words.is_empty() {
        return key.to_string();
    }
    let words: Vec<String> = words
        .into_iter()
        .map(|w| {
            // keep acronyms (`LLM`) as they are
            if w.chars().count() > 1 && w.chars().all(|c| c.is_uppercase() || c.is_ascii_digit()) {
                w
            } else {
                w.to_lowercase()
            }
        })
        .collect();
    let mut out = words.join(" ");
    if let Some(f) = out.chars().next() {
        if f.is_lowercase() {
            let upper: String = f.to_uppercase().collect();
            out.replace_range(..f.len_utf8(), &upper);
        }
    }
    out
}

const ALL_KINDS: [Kind; 11] = [
    Kind::Start,
    Kind::Conditional,
    Kind::Merge,
    Kind::End,
    Kind::Agent,
    Kind::Tool,
    Kind::UpdateState,
    Kind::Human,
    Kind::Subgraph,
    Kind::Model,
    Kind::ToolNode,
];

/// `Priority agent (AI agent)` -> ("Priority agent", Kind::Agent). This is the docstring the
/// exporter writes, so a Graphelier-exported file round-trips with its names and node types.
fn parse_marker(doc: &str) -> Option<(String, Kind)> {
    let doc = doc.trim();
    let open = doc.rfind(" (")?;
    if !doc.ends_with(')') {
        return None;
    }
    let label = &doc[open + 2..doc.len() - 1];
    let kind = ALL_KINDS.iter().copied().find(|k| k.label() == label)?;
    if matches!(kind, Kind::Start | Kind::End | Kind::Conditional) {
        return None;
    }
    Some((doc[..open].trim().to_string(), kind))
}

fn infer_kind(key: &str, hint: &str, body: &str) -> Kind {
    let k = key.to_lowercase();
    let h = hint.to_lowercase();
    let b = body.to_lowercase();
    let has = |s: &str, words: &[&str]| words.iter().any(|w| s.contains(w));
    if has(&h, &["toolnode", "tool_node"]) {
        return Kind::ToolNode;
    }
    if has(&h, &["create_react_agent", "create_agent", "agent"]) {
        return Kind::Agent;
    }
    if has(&k, &["agent", "assistant", "llm", "model", "chatbot", "planner", "supervisor", "researcher", "writer", "reviewer"])
        || has(&b, &["llm.invoke", "model.invoke", "chat_model", "chatopenai", "chatanthropic", ".bind_tools(", "llm.", "ainvoke("])
    {
        return Kind::Agent;
    }
    if has(&k, &["tool"]) {
        return Kind::Tool;
    }
    if has(&k, &["merge", "join", "collect", "aggregate", "combine", "gather"]) {
        return Kind::Merge;
    }
    if has(&k, &["update_state", "set_state", "reduce"]) {
        return Kind::UpdateState;
    }
    Kind::Tool
}

/// Rewrite `state["k"]` and a differently named parameter into `state.k`. `state.get("k")` stays as it is: `state.k`
/// becomes `state["k"]` again, which fails while the key is not set.
fn normalize_cond(src: &str, toks: &[Token], param: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let mut cursor = toks.first().map_or(0, |t| t.span.start);
    let is_ident = |s: &str| !s.is_empty() && s.chars().all(|c| c == '_' || c.is_alphanumeric());
    while i < toks.len() {
        let t = &toks[i];
        out.push_str(src.get(cursor..t.span.start).unwrap_or(""));
        let tk = |j: usize| toks.get(j).map(|t| &t.tok);
        if matches!(&t.tok, Tok::Name(n) if !param.is_empty() && n == param) {
            if let (Some(Tok::Op("[")), Some(Tok::Str(k)), Some(Tok::Op("]"))) = (tk(i + 1), tk(i + 2), tk(i + 3)) {
                if is_ident(k) {
                    out.push_str(&format!("state.{k}"));
                    cursor = toks[i + 3].span.end;
                    i += 4;
                    continue;
                }
            }
            out.push_str("state");
        } else {
            out.push_str(src.get(t.span.clone()).unwrap_or(""));
        }
        cursor = t.span.end;
        i += 1;
    }
    out.trim().to_string()
}

// ---------------------------------------------------------------------------------------------
// Router analysis
// ---------------------------------------------------------------------------------------------

impl Cx<'_> {
    /// `return "x"` -> "x" (also constants and END).
    fn return_key(&self, toks: &[Token]) -> Option<String> {
        if !matches!(toks.first().map(|t| &t.tok), Some(Tok::Name(n)) if n == "return") {
            return None;
        }
        let e = parse_expr(self.src, &toks[1..])?;
        self.resolve_str(&e)
    }

    /// Graphelier's "for each item" router (`nodegen::map_router_def`): a body that is only
    /// `return _send_each(state, "list", "item", ["a", ...]) or "default"`, with an optional `lambda state, item: ..` for
    /// what a node receives. Gives (list key, item key, default branch, that expression or "").
    fn map_router(&self, d: &DefInfo) -> Option<(String, String, String, String)> {
        let start = d.body.start + usize::from(d.docstring.is_some());
        if start + 1 != d.body.end {
            return None;
        }
        let toks = &self.lines.get(start)?.toks;
        if !matches!(toks.first().map(|t| &t.tok), Some(Tok::Name(n)) if n == "return") {
            return None;
        }
        let mut depth = 0i32;
        let or = toks.iter().position(|t| {
            match &t.tok {
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                _ => {}
            }
            depth == 0 && matches!(&t.tok, Tok::Name(n) if n == "or")
        })?;
        // `lambda state, item: ..` as the last argument is cut out first: its comma is not an argument separator
        let mut call = toks[1..or].to_vec();
        let mut payload = String::new();
        if let Some(at) = call.iter().position(|t| matches!(&t.tok, Tok::Name(n) if n == "lambda")) {
            let head: Vec<&Tok> = call.iter().skip(at + 1).take(4).map(|t| &t.tok).collect();
            let shaped = matches!(head.as_slice(), [Tok::Name(a), Tok::Op(","), Tok::Name(b), Tok::Op(":")] if a == "state" && b == "item");
            let close = call.len().checked_sub(1)?;
            if !shaped || at == 0 || close <= at + 5 {
                return None;
            }
            payload = payload_expr(self.src.get(call[at + 5].span.start..call[close].span.start)?.trim());
            call.drain(at - 1..close); // with the comma before it
        }
        let Expr::Call { func, args, .. } = parse_expr(self.src, &call)? else { return None };
        let default = self.resolve_str(&parse_expr(self.src, &toks[or + 1..])?)?;
        let (list, item) = match (func.last_name(), args.as_slice()) {
            (Some("_send_each"), [Expr::Name(p), list, item, Expr::List(_)]) if *p == d.param => (list, item),
            _ => return None,
        };
        Some((self.resolve_str(list)?, self.resolve_str(item)?, default, payload))
    }

    /// `state.k` somewhere in the router, other than a method call such as `state.get(..)`.
    fn reads_attributes(&self, d: &DefInfo) -> bool {
        self.lines[d.body.clone()].iter().any(|l| {
            l.toks.iter().enumerate().any(|(i, t)| {
                let next = |by: usize| l.toks.get(i + by).map(|t| &t.tok);
                let starts = i == 0 || !matches!(l.toks[i - 1].tok, Tok::Op("."));
                starts && matches!(&t.tok, Tok::Name(n) if *n == d.param) && matches!((next(1), next(2)), (Some(Tok::Op(".")), Some(Tok::Name(_)))) && !matches!(next(3), Some(Tok::Op("(")))
            })
        })
    }

    /// Read a router written as `if cond: return "a"` / `elif` / `else` / `return "b"`.
    fn decompose_router(&self, d: &DefInfo) -> Option<Vec<(String, Option<String>)>> {
        let mut i = d.body.start;
        if d.docstring.is_some() {
            i += 1;
        }
        let end = d.body.end;
        if i >= end {
            return None;
        }
        let base = self.lines[i].indent;
        let mut out: Vec<(String, Option<String>)> = vec![];
        let mut closed = false;
        while i < end {
            let l = &self.lines[i];
            if l.indent != base || closed {
                return None;
            }
            match l.first_name() {
                Some("if" | "elif") => {
                    let colon = find_top_op(&l.toks, ":")?;
                    let cond = normalize_cond(self.src, &l.toks[1..colon], &d.param);
                    let inline = &l.toks[colon + 1..];
                    if !inline.is_empty() {
                        out.push((self.return_key(inline)?, Some(cond)));
                        i += 1;
                    } else {
                        let b = self.lines.get(i + 1).filter(|b| i + 1 < end && b.indent > base)?;
                        out.push((self.return_key(&b.toks)?, Some(cond)));
                        if self.lines.get(i + 2).is_some_and(|n| i + 2 < end && n.indent > base) {
                            return None;
                        }
                        i += 2;
                    }
                }
                Some("else") => {
                    let colon = find_top_op(&l.toks, ":")?;
                    let inline = &l.toks[colon + 1..];
                    if !inline.is_empty() {
                        out.push((self.return_key(inline)?, None));
                        i += 1;
                    } else {
                        let b = self.lines.get(i + 1).filter(|b| i + 1 < end && b.indent > base)?;
                        out.push((self.return_key(&b.toks)?, None));
                        i += 2;
                    }
                    closed = true;
                }
                Some("return") => {
                    out.push((self.return_key(&l.toks)?, None));
                    i += 1;
                    closed = true;
                }
                _ => return None,
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// Every literal a function can return (used when there is no path map).
    fn return_keys(&self, d: &DefInfo) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for i in d.body.clone() {
            let l = &self.lines[i];
            // also handle `if x: return "a"` one-liners
            let start = l.toks.iter().position(|t| matches!(&t.tok, Tok::Name(n) if n == "return"));
            let Some(s) = start else { continue };
            if let Some(e) = parse_expr(self.src, &l.toks[s + 1..]) {
                let mut keys = vec![];
                self.collect_keys(&e, &mut keys);
                for k in keys {
                    if !out.contains(&k) {
                        out.push(k);
                    }
                }
            }
        }
        out
    }

    fn collect_keys(&self, e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Str(_) | Expr::Name(_) | Expr::Attr(..) => {
                if let Some(s) = self.resolve_str(e) {
                    out.push(s)
                }
            }
            Expr::List(items) | Expr::Tuple(items) => items.iter().for_each(|i| self.collect_keys(i, out)),
            Expr::Bin(parts) => {
                // `a if cond else b`: only the first and last operands are results
                if let Some(f) = parts.first() {
                    self.collect_keys(f, out);
                }
                if parts.len() > 1 {
                    self.collect_keys(parts.last().unwrap(), out);
                }
            }
            _ => {}
        }
    }

    /// Run-time routing targets declared by a node function.
    fn dynamic_targets(&self, d: &DefInfo) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        if let Some(r) = &d.ret {
            r.literal_strings(&mut out);
        }
        for i in d.body.clone() {
            let toks = &self.lines[i].toks;
            for (k, t) in toks.iter().enumerate() {
                let arg_start = match &t.tok {
                    Tok::Name(n) if n == "goto" && matches!(toks.get(k + 1).map(|t| &t.tok), Some(Tok::Op("="))) => k + 2,
                    Tok::Name(n) if n == "Send" && matches!(toks.get(k + 1).map(|t| &t.tok), Some(Tok::Op("("))) => k + 2,
                    _ => continue,
                };
                let mut depth = 0i32;
                let mut end = arg_start;
                while end < toks.len() {
                    match &toks[end].tok {
                        Tok::Op("(" | "[" | "{") => depth += 1,
                        Tok::Op(")" | "]" | "}") => {
                            if depth == 0 {
                                break;
                            }
                            depth -= 1;
                        }
                        Tok::Op(",") if depth == 0 => break,
                        _ => {}
                    }
                    end += 1;
                }
                if let Some(e) = parse_expr(self.src, &toks[arg_start..end]) {
                    self.collect_keys(&e, &mut out);
                }
            }
        }
        let mut seen = HashSet::new();
        out.retain(|k| seen.insert(k.clone()));
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Graph construction
// ---------------------------------------------------------------------------------------------

struct Group {
    key: String,
    ctor_line: usize,
    state_arg: Option<String>,
    ctor_chain: Vec<Link>,
    wiring: Vec<(usize, Vec<Link>)>,
    compile_lines: Vec<usize>,
    compiles: Vec<Link>,
    mixed: bool,
    unknown: Vec<(usize, String)>,
}

struct B<'a, 'b> {
    cx: &'b Cx<'a>,
    /// The line (index) of the builder call being read: a function name means what it means there.
    at: usize,
    g: Graph,
    by_key: HashMap<String, NodeId>,
    idents: HashSet<String>,
    incoming: HashMap<NodeId, usize>,
    warnings: Vec<String>,
    nodes_src: HashMap<NodeId, NodeSrc>,
    /// Nodes taken for agents from their code alone (no Graphelier docstring, no agent constructor).
    inferred_agents: Vec<NodeId>,
    routers_src: HashMap<NodeId, RouterSrc>,
    /// By the function (its line, or its name when it is not in this file) and the destinations.
    routers_seen: HashMap<(String, String), NodeId>,
    router_count: usize,
    dynamic: Vec<(NodeId, Vec<String>)>,
}

impl<'a, 'b> B<'a, 'b> {
    fn unique_ident(&mut self, base: &str) -> String {
        let mut id = base.to_string();
        let mut n = 2;
        while self.idents.contains(&id) {
            id = format!("{base}_{n}");
            n += 1;
        }
        self.idents.insert(id.clone());
        id
    }

    fn warn(&mut self, line: usize, msg: impl Into<String>) {
        self.warnings.push(format!("line {line}: {}", msg.into()));
    }

    fn endpoint(&mut self, key: &str) -> NodeId {
        if let Some(id) = self.by_key.get(key) {
            return *id;
        }
        let id = match key {
            START_KEY => {
                self.idents.insert(START_KEY.into());
                self.g.push_node(Kind::Start, "Start".into(), START_KEY.into(), vec![])
            }
            END_KEY => {
                self.idents.insert(END_KEY.into());
                self.g.push_node(Kind::End, "End".into(), END_KEY.into(), vec![])
            }
            _ => {
                self.warnings
                    .push(format!("node \"{key}\" is used in an edge but never added with add_node"));
                let ident = self.unique_ident(key);
                self.g.push_node(Kind::Tool, humanize(key), ident, vec![])
            }
        };
        self.by_key.insert(key.to_string(), id);
        id
    }

    fn add_edge(&mut self, from: NodeId, port: usize, to: NodeId, kind: EdgeKind) {
        if self.g.edges.iter().any(|e| e.from == from && e.port == port && e.to == to) {
            return;
        }
        let to_port = if self.g.node(to).is_some_and(|n| n.kind == Kind::Merge) {
            *self.incoming.get(&to).unwrap_or(&0) % Kind::Merge.inputs()
        } else {
            0
        };
        *self.incoming.entry(to).or_insert(0) += 1;
        self.g.edges.push(Edge { from, port, to, to_port, kind });
    }

    fn hint(e: &Expr) -> String {
        match e {
            Expr::Call { func, .. } => format!("{}(...)", func.dotted().unwrap_or_default()),
            Expr::Other(r) => r.clone(),
            other => other.dotted().unwrap_or_default(),
        }
    }

    /// Whether a node's callable is a compiled graph: `other.compile()` itself, or a name assigned from one
    /// (`research = research_builder.compile()`). Such a node is a subgraph; what it runs stays in the source.
    fn compiled_graph(&self, callable: &Expr) -> bool {
        let compiles = |e: &str| e.trim_end().ends_with(')') && e.contains(".compile(");
        match callable {
            Expr::Call { func, .. } => func.dotted().is_some_and(|f| f.ends_with(".compile")),
            Expr::Name(n) => self.cx.src.lines().any(|l| {
                let l = l.trim_start();
                l.strip_prefix(n.as_str()).and_then(|r| r.trim_start().strip_prefix('=')).is_some_and(|r| !r.starts_with('=') && compiles(r))
            }),
            _ => false,
        }
    }

    /// Whether a node's callable is LangGraph's `ToolNode`: the call itself, or a name assigned from one.
    fn tool_node(&self, callable: &Expr) -> bool {
        match callable {
            Expr::Call { func, .. } => func.last_name() == Some("ToolNode"),
            Expr::Name(n) => self.cx.src.lines().any(|l| {
                l.trim_start().strip_prefix(n.as_str()).and_then(|r| r.trim_start().strip_prefix('=')).is_some_and(|r| {
                    let r = r.trim_start();
                    r.starts_with("ToolNode(") || r.starts_with("_loop_tools(ToolNode(")
                })
            }),
            _ => false,
        }
    }

    /// A node that calls a model itself, whose branch leads to a tool node that comes back to it, is the model step of
    /// a drawn agent loop, not an agent of its own.
    fn model_steps(&mut self) {
        let next = |g: &Graph, from: NodeId| g.edges.iter().filter(move |e| e.from == from).map(|e| e.to).collect::<Vec<_>>();
        let is = |g: &Graph, id: NodeId, k: Kind| g.node(id).is_some_and(|n| n.kind == k);
        let looped: Vec<NodeId> = self
            .inferred_agents
            .iter()
            .copied()
            .filter(|&id| {
                let branch = next(&self.g, id).into_iter().flat_map(|t| if is(&self.g, t, Kind::Conditional) { next(&self.g, t) } else { vec![t] }).collect::<Vec<_>>();
                branch.into_iter().any(|t| is(&self.g, t, Kind::ToolNode) && next(&self.g, t).contains(&id))
            })
            .collect();
        for id in looped {
            if let Some(n) = self.g.node_mut(id) {
                n.kind = Kind::Model;
            }
        }
    }

    fn register(&mut self, key: &str, callable: Option<&Expr>, args_text: String, extra_dest: Vec<String>, line: usize) {
        if key == START_KEY || key == END_KEY {
            return;
        }
        if self.by_key.contains_key(key) {
            self.warn(line, format!("node \"{key}\" is added more than once; keeping the first"));
            return;
        }
        let def = callable.and_then(|c| self.cx.find_def(c, self.at)).cloned();
        let hint = callable.map(Self::hint).unwrap_or_default();
        let body = def
            .as_ref()
            .map(|d| self.cx.src[d.span.clone()].to_string())
            .unwrap_or_default();
        let marker = def.as_ref().and_then(|d| d.docstring.as_deref()).and_then(parse_marker);
        let marker_free = marker.is_none();
        let (name, kind) = match marker {
            Some((n, k)) => (n, k),
            None if callable.is_some_and(|c| self.compiled_graph(c)) => (humanize(key), Kind::Subgraph),
            None if callable.is_some_and(|c| self.tool_node(c)) => (humanize(key), Kind::ToolNode),
            None => (humanize(key), infer_kind(key, &hint, &body)),
        };
        // an agent only by the look of its code: `model_steps` may find it is one model step of a drawn loop
        let guessed = marker_free && kind == Kind::Agent && !hint.to_lowercase().contains("agent") && !body.contains("create_agent(") && !body.contains("create_react_agent(");
        let ident = self.unique_ident(key);
        let id = self.g.push_node(kind, name, ident, vec![]);
        self.by_key.insert(key.to_string(), id);
        if guessed {
            self.inferred_agents.push(id);
        }
        self.nodes_src.insert(id, NodeSrc { args: args_text });
        let mut dest = extra_dest;
        if let Some(d) = &def {
            dest.extend(self.cx.dynamic_targets(d));
        }
        if !dest.is_empty() {
            self.dynamic.push((id, dest));
        }
    }

    fn register_add_node(&mut self, l: &Link, src: &str, line: usize) {
        let kw = |n: &str| l.kwargs.iter().find(|(k, _)| k == n).map(|(_, v)| v);
        let (name_e, callable): (Option<&Expr>, Option<&Expr>) = match l.args.len() {
            0 => (kw("node"), kw("action").or(kw("runnable"))),
            1 => {
                if let Some(a) = kw("action").or(kw("runnable")) {
                    (Some(&l.args[0]), Some(a))
                } else if self.cx.resolve_str(&l.args[0]).is_some() {
                    (Some(&l.args[0]), None)
                } else {
                    (None, Some(&l.args[0]))
                }
            }
            _ => (Some(&l.args[0]), Some(&l.args[1])),
        };
        let key = match (name_e, callable) {
            (Some(n), _) => self.cx.resolve_str(n),
            (None, Some(c)) => c.last_name().map(str::to_string),
            _ => None,
        };
        let Some(key) = key else {
            self.warn(line, "add_node with a name that isn't a string literal was skipped");
            return;
        };
        let mut dest = vec![];
        if let Some(d) = kw("destinations") {
            match d {
                Expr::Dict(pairs) => pairs.iter().for_each(|(k, _)| self.cx.collect_keys(k, &mut dest)),
                other => self.cx.collect_keys(other, &mut dest),
            }
        }
        let mut args_text = src.get(l.args_span.clone()).unwrap_or("").to_string();
        if l.args_span.is_empty() {
            // expanded from a loop: the source text names the loop variable, so write the values
            args_text = format!("{}, {}", crate::nodegen::py_str(&key), callable.and_then(|c| c.dotted()).unwrap_or_else(|| key.clone()));
            if !l.kwargs.is_empty() {
                self.warn(line, "add_node options inside a loop aren't kept if the builder calls are regenerated");
            }
        }
        self.register(&key, callable, args_text, dest, line);
    }

    /// The arguments of `compile()`: what a workflow setting can show is read, the rest is said to stay in the source.
    fn compile_options(&mut self, l: &Link) {
        for (name, value) in &l.kwargs {
            let call = match value {
                Expr::Call { func, args, .. } => func.last_name().map(|f| (f, args.first())),
                _ => None,
            };
            if matches!(value, Expr::Name(n) if n == "None") {
                continue;
            }
            match (name.as_str(), call) {
                ("interrupt_before" | "interrupt_after", _) => {
                    let ids: Option<Vec<NodeId>> = match value {
                        Expr::Str(all) if all == "*" => Some(self.g.nodes.iter().filter(|n| !matches!(n.kind, Kind::Start | Kind::End)).map(|n| n.id).collect()),
                        Expr::List(v) | Expr::Tuple(v) => v.iter().map(|e| self.cx.resolve_str(e).and_then(|k| self.by_key.get(&k).copied())).collect(),
                        _ => None,
                    };
                    let Some(ids) = ids else {
                        self.warnings.push(format!("compile({name}=…) isn't a literal list of node names: its breakpoints aren't shown"));
                        continue;
                    };
                    for id in ids {
                        if let Some(n) = self.g.node_mut(id) {
                            if name == "interrupt_before" {
                                n.cfg.pause_before = true;
                            } else {
                                n.cfg.pause_after = true;
                            }
                        }
                    }
                }
                ("checkpointer", Some(("InMemorySaver" | "MemorySaver", _))) => self.g.settings.checkpointer = true,
                // Graphelier's own helper: `True` says the graph needs one; the setting only when nothing else explains it
                ("checkpointer", Some(("_checkpointer", arg))) => {
                    let explained = self.g.nodes.iter().any(|n| n.kind == Kind::Human || n.cfg.pause_before || n.cfg.pause_after || !n.cfg.approve_tools.is_empty());
                    if matches!(arg, Some(Expr::Name(v)) if v == "True") && !explained {
                        self.g.settings.checkpointer = true;
                    }
                }
                ("cache", Some(("InMemoryCache" | "_node_cache", _))) => {}
                _ => self.warnings.push(format!("compile({name}=…) stays in the source and isn't shown; Run in Graphelier doesn't use it")),
            }
        }
    }

    fn register_sequence(&mut self, l: &Link, line: usize) -> Vec<String> {
        let mut keys = vec![];
        let Some(Expr::List(items) | Expr::Tuple(items)) = l.args.first() else {
            self.warn(line, "add_sequence with a non-literal list was skipped");
            return keys;
        };
        for it in items {
            let (key, callable) = match it {
                Expr::Tuple(p) if p.len() == 2 => (self.cx.resolve_str(&p[0]), Some(&p[1])),
                other => (other.last_name().map(str::to_string), Some(other)),
            };
            let Some(key) = key else {
                self.warn(line, "add_sequence item skipped (can't tell its name)");
                continue;
            };
            let call_text = callable.and_then(|c| c.dotted()).unwrap_or_else(|| key.clone());
            self.register(&key, callable, format!("\"{key}\", {call_text}"), vec![], line);
            keys.push(key);
        }
        keys
    }

    fn keys_of(&self, e: &Expr) -> Vec<String> {
        match e {
            Expr::List(items) | Expr::Tuple(items) => items.iter().filter_map(|i| self.cx.resolve_str(i)).collect(),
            other => self.cx.resolve_str(other).into_iter().collect(),
        }
    }

    fn conditional(&mut self, source: NodeId, path: &Expr, map: Option<&Expr>, line: usize) {
        // Graphelier's form of a branch with several destinations: `lambda state: {"a": ["a:x", "a:y"], ...}[router(state)]`
        let fan_out = fan_out_path(path);
        let path = fan_out.as_ref().map_or(path, |(router, _)| router);
        let fn_name = match path {
            Expr::Name(_) | Expr::Attr(..) => path.last_name().unwrap_or("router").to_string(),
            Expr::Call { func, .. } => func.last_name().unwrap_or("router").to_string(),
            _ => {
                self.router_count += 1;
                format!("router_{}", self.router_count)
            }
        };
        let def = self.cx.find_def(path, self.at).cloned();

        // 1. destinations: (rule key, destination node key)
        let mut entries: Vec<(String, String)> = vec![];
        match map {
            Some(Expr::Dict(pairs)) => {
                for (k, v) in pairs {
                    match (self.cx.resolve_str(k), self.cx.resolve_str(v)) {
                        (Some(k), Some(v)) => entries.push((k, v)),
                        _ => self.warn(line, "a path_map entry that isn't a literal was skipped"),
                    }
                }
            }
            Some(Expr::List(_) | Expr::Tuple(_)) => {
                for k in self.keys_of(map.unwrap()) {
                    entries.push((k.clone(), k));
                }
            }
            Some(_) => self.warn(line, "path_map isn't a literal dict or list; destinations unknown"),
            None => {
                if fn_name == "tools_condition" {
                    entries.push(("tools".into(), "tools".into()));
                    entries.push((END_KEY.into(), END_KEY.into()));
                } else if let Some(d) = &def {
                    let mut keys = vec![];
                    if let Some(r) = &d.ret {
                        r.literal_strings(&mut keys);
                    }
                    if keys.is_empty() {
                        keys = self.cx.return_keys(d);
                    }
                    for k in keys {
                        entries.push((k.clone(), k));
                    }
                } else {
                    self.warn(line, format!("couldn't find router `{fn_name}` in this file; its destinations are unknown"));
                }
            }
        }

        // a fan-out path: one entry per destination, under the branch the router returns (rules are made per branch below)
        if let Some((_, lists)) = &fan_out {
            let by_key: Vec<(String, String)> = std::mem::take(&mut entries);
            for (branch, keys) in lists {
                for k in keys {
                    match by_key.iter().find(|(key, _)| key == k) {
                        Some((_, dest)) => entries.push((branch.clone(), dest.clone())),
                        None => self.warn(line, format!("branch “{branch}” names the path_map key “{k}”, which isn't in the map; skipped")),
                    }
                }
            }
        }

        // a "for each item" router: two branches, the items' nodes under every key but the default's
        let map_mode = def.as_ref().and_then(|d| self.cx.map_router(d));
        if let Some((_, _, default, _)) = &map_mode {
            let each = entries
                .iter()
                .find(|(k, _)| k != default)
                .map_or("each item".to_string(), |(k, _)| k.split_once(':').map_or(k.as_str(), |(b, _)| b).to_string());
            entries = entries.into_iter().map(|(k, dst)| (if &k == default { k } else { each.clone() }, dst)).collect();
        }

        // 2. rules (with conditions when the router is a simple if/return chain)
        let decomposed = match &map_mode {
            Some((_, _, default, _)) => {
                let each = entries.iter().find(|(k, _)| k != default).map(|(k, _)| k.clone());
                Some(each.into_iter().map(|k| (k, None)).chain([(default.clone(), None)]).collect::<Vec<_>>())
            }
            None => def.as_ref().and_then(|d| self.cx.decompose_router(d)),
        };
        let opaque = |key: &str| Rule {
            name: key.to_string(),
            expr: Some(format!("{fn_name}(state) == \"{key}\"")),
        };
        // each rule with its destinations (several when a fan-out branch runs nodes in parallel)
        let dests_of = |key: &str| entries.iter().filter(|(k, _)| k == key).map(|(_, d)| d.clone()).collect::<Vec<_>>();
        let mut rules: Vec<(Rule, Vec<String>)> = vec![];
        match (&decomposed, entries.is_empty()) {
            (Some(d), false) => {
                for (key, cond) in d {
                    let dests = dests_of(key);
                    if !dests.is_empty() {
                        rules.push((Rule { name: key.clone(), expr: cond.clone() }, dests));
                    }
                }
                for (k, _) in &entries {
                    if !rules.iter().any(|(r, _)| &r.name == k) {
                        rules.push((opaque(k), dests_of(k)));
                    }
                }
            }
            (Some(d), true) => {
                for (key, cond) in d {
                    rules.push((Rule { name: key.clone(), expr: cond.clone() }, vec![key.clone()]));
                }
            }
            (None, _) => {
                for (k, _) in &entries {
                    if !rules.iter().any(|(r, _)| &r.name == k) {
                        rules.push((opaque(k), dests_of(k)));
                    }
                }
            }
        }
        // 3. node (reused when the same router with the same destinations appears twice)
        let sig = rules.iter().map(|(r, d)| format!("{}>{}", r.name, d.join("+"))).collect::<Vec<_>>().join("|");
        let function = def.as_ref().map_or_else(|| path.dotted().unwrap_or_else(|| fn_name.clone()), |d| d.line.to_string());
        let seen = (function, sig);
        if let Some(&existing) = self.routers_seen.get(&seen) {
            self.add_edge(source, 0, existing, EdgeKind::Static);
            return;
        }
        let ident = self.unique_ident(&fn_name);
        let name = match def.as_ref().and_then(|d| d.docstring.as_deref()) {
            Some(doc) if doc.lines().count() == 1 && doc.split_whitespace().count() <= 4 && !doc.trim_end().ends_with(['.', ':']) => doc.trim().to_string(),
            _ => humanize(&fn_name),
        };
        let rule_list: Vec<Rule> = rules.iter().map(|(r, _)| r.clone()).collect();
        let id = self.g.push_node(Kind::Conditional, name, ident, rule_list.clone());
        if let (Some((list, item, _, payload)), Some(n)) = (&map_mode, self.g.node_mut(id)) {
            n.cfg.map_over = list.clone();
            n.cfg.map_as = item.clone();
            n.cfg.map_payload = payload.clone();
        }
        self.routers_seen.insert(seen, id);
        self.routers_src.insert(
            id,
            RouterSrc {
                callable: path.dotted().unwrap_or_else(|| fn_name.clone()),
                def_span: def.as_ref().map(|d| d.span.clone()),
                rules: rule_list,
                // a fan-out is always written with its map (and its lambda) again
                had_map: map.is_some() || fan_out.is_some(),
                attributes: def.as_ref().is_some_and(|d| self.cx.reads_attributes(d)),
            },
        );
        self.add_edge(source, 0, id, EdgeKind::Static);
        for (i, (_, dests)) in rules.iter().enumerate() {
            for dest in dests {
                let to = self.endpoint(dest);
                self.add_edge(id, i, to, EdgeKind::Static);
            }
        }
    }
}

fn module_docstring(cx: &Cx) -> Option<String> {
    let l = cx.lines.first()?;
    if l.toks.len() == 1 {
        if let Tok::Str(s) = &l.toks[0].tok {
            let first = s.trim().lines().next()?.trim().to_string();
            let cleaned = first
                .trim_end_matches('.')
                .trim_end_matches(" — generated by Relay")
                .trim_end_matches(" - generated by Relay")
                .trim_end_matches(" — generated by Graphelier")
                .trim_end_matches(" - generated by Graphelier")
                .trim()
                .to_string();
            if !cleaned.is_empty() && cleaned.len() <= 60 {
                return Some(cleaned);
            }
        }
    }
    None
}

fn state_fields(cx: &Cx, class_name: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for (i, l) in cx.lines.iter().enumerate() {
        if l.first_name() != Some("class") || !matches!(l.toks.get(1).map(|t| &t.tok), Some(Tok::Name(n)) if n == class_name) {
            continue;
        }
        let mut j = i + 1;
        while j < cx.lines.len() && cx.lines[j].indent > l.indent {
            let b = &cx.lines[j];
            if let (Some(Tok::Name(name)), Some(Tok::Op(":"))) = (b.toks.first().map(|t| &t.tok), b.toks.get(1).map(|t| &t.tok)) {
                let rest = &b.toks[2..];
                let end = find_top_op(rest, "=").unwrap_or(rest.len());
                let mut ty = raw_text(cx.src, &rest[..end]);
                // Graphelier's own export: the reducer is written again where it is needed
                if ty == crate::model::TOLERANT_MESSAGES_TYPE {
                    ty = crate::model::MESSAGES_TYPE.into();
                }
                out.push((name.clone(), ty));
            }
            j += 1;
        }
        break;
    }
    out
}

/// The graph node name of an `Agent(...)` statement: its top-level `node=".."`, else `name=".."`.
fn agent_name_kwarg(toks: &[Token]) -> Option<String> {
    let (mut depth, mut name, mut node) = (0i32, None, None);
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => depth -= 1,
            Tok::Name(n) if depth == 1 && (n == "name" || n == "node") => {
                if let (Some(Token { tok: Tok::Op("="), .. }), Some(Token { tok: Tok::Str(s), .. })) = (toks.get(i + 1), toks.get(i + 2)) {
                    if n == "name" { name = Some(s.clone()) } else { node = Some(s.clone()) }
                }
            }
            _ => {}
        }
    }
    node.or(name)
}

/// Fallback for files that describe their flow with a `Workflow(agents=[..], routes={..})` object (a thin
/// layer over LangGraph) instead of calling `StateGraph` themselves. `None` when there is no such object.
///
/// Each `Agent(name=..)` listed in `agents` becomes a node, `"node": route(fn, "a", "b")` becomes a router
/// with one branch per target, `"node": END` an edge to End. The result has no provenance: Export writes a
/// plain LangGraph module, it cannot patch this file.
fn import_workflow_framework(cx: &Cx, src: &str, path: Option<&Path>) -> Option<Result<Imported, String>> {
    let mut workflow: Option<(usize, Expr)> = None;
    let mut agent_names: HashMap<String, Option<String>> = HashMap::new();
    for (i, line) in cx.lines.iter().enumerate() {
        if line.indent != 0 {
            continue;
        }
        // `Agent(...)` calls often contain lambdas the expression parser skips, so read `name=".."` from the tokens.
        if let [Token { tok: Tok::Name(var), .. }, Token { tok: Tok::Op("="), .. }, Token { tok: Tok::Name(ctor), .. }, Token { tok: Tok::Op("("), .. }, ..] =
            line.toks.as_slice()
        {
            if ctor == "Agent" {
                agent_names.insert(var.clone(), agent_name_kwarg(&line.toks));
                continue;
            }
        }
        let Some(Stmt::Assign { value, .. }) = parse_stmt(src, &cx.lines[i]) else { continue };
        if workflow.is_none() && matches!(&value, Expr::Call { func, .. } if func.last_name() == Some("Workflow")) {
            workflow = Some((i, value));
        }
    }
    let (wf_line, Expr::Call { kwargs, .. }) = workflow? else { return None };
    let kw = |n: &str| kwargs.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let (Some(Expr::List(agents) | Expr::Tuple(agents)), Some(Expr::Dict(routes))) = (kw("agents"), kw("routes")) else {
        return Some(Err("Found `Workflow(...)` but could not read its `agents=[...]` list and `routes={...}` dict.".into()));
    };

    let mut b = B {
        cx,
        at: wf_line,
        g: Graph::default(),
        by_key: HashMap::new(),
        idents: HashSet::new(),
        incoming: HashMap::new(),
        warnings: vec![],
        nodes_src: HashMap::new(),
        inferred_agents: vec![],
        routers_src: HashMap::new(),
        routers_seen: HashMap::new(),
        router_count: 0,
        dynamic: vec![],
    };
    let ln = line_no(src, cx.lines[wf_line].span.start);
    b.warnings.push(format!(
        "line {ln}: this file builds its flow with `Workflow(...)`, not `StateGraph`. It was read as a graph; Export writes plain LangGraph code, not this format."
    ));

    // nodes
    let mut order: Vec<String> = vec![];
    for a in agents {
        let Some(var) = a.dotted() else {
            b.warn(ln, "an entry in `agents` that isn't a plain name was skipped");
            continue;
        };
        let name = match agent_names.get(&var) {
            Some(n) => n.clone(),
            None => {
                b.warn(ln, format!("`{var}` is in `agents` but no `{var} = Agent(...)` was found; using its variable name"));
                None
            }
        }
        .unwrap_or_else(|| var.clone());
        if b.by_key.contains_key(&name) {
            continue;
        }
        let ident = b.unique_ident(&name);
        let id = b.g.push_node(Kind::Agent, humanize(&name), ident, vec![]);
        b.by_key.insert(name.clone(), id);
        order.push(name);
    }
    if order.is_empty() {
        return Some(Err("`Workflow(...)` lists no agents.".into()));
    }

    // entry: the agent names the `start` expression mentions, first one is the real edge, the rest dynamic
    let start = b.endpoint(START_KEY);
    let raw = match kw("start") {
        Some(Expr::Other(r)) => r.clone(),
        Some(Expr::Call { args_span, .. }) => src[args_span.clone()].to_string(),
        Some(e) => cx.resolve_str(e).map(|s| format!("\"{s}\"")).unwrap_or_default(),
        None => String::new(),
    };
    let mut mentioned: Vec<(usize, &String)> = order
        .iter()
        .filter_map(|n| [format!("\"{n}\""), format!("'{n}'")].iter().filter_map(|q| raw.find(q.as_str())).min().map(|p| (p, n)))
        .collect();
    mentioned.sort();
    if mentioned.is_empty() {
        mentioned.push((0, &order[0]));
        b.warn(ln, format!("couldn't tell which agent runs first; assumed `{}`", order[0]));
    }
    for (i, (_, n)) in mentioned.iter().enumerate() {
        let to = b.endpoint(n);
        b.add_edge(start, 0, to, if i == 0 { EdgeKind::Static } else { EdgeKind::Dynamic });
    }

    // routes
    for (k, v) in routes {
        let Some(from_key) = cx.resolve_str(k) else {
            b.warn(ln, "a route whose key isn't a literal was skipped");
            continue;
        };
        if !b.by_key.contains_key(&from_key) {
            b.warn(ln, format!("route from \"{from_key}\", which is not in `agents`"));
        }
        let from = b.endpoint(&from_key);
        match v {
            Expr::Call { func, args, .. } if func.last_name() == Some("route") && !args.is_empty() => {
                let targets = Expr::List(args[1..].to_vec());
                b.conditional(from, &args[0], Some(&targets), ln);
            }
            other => match cx.resolve_str(other) {
                Some(t) => {
                    let to = b.endpoint(&t);
                    b.add_edge(from, 0, to, EdgeKind::Static);
                }
                None => b.warn(ln, format!("the route from \"{from_key}\" isn't `route(...)`, `END` or a node name; skipped")),
            },
        }
    }
    // `finish=` names the agent that ends the run
    if let Some(f) = kw("finish").and_then(|e| cx.resolve_str(e)) {
        if let Some(&id) = b.by_key.get(&f) {
            if !b.g.edges.iter().any(|e| e.from == id) {
                let end = b.endpoint(END_KEY);
                b.add_edge(id, 0, end, EdgeKind::Static);
            }
        }
    }

    let state_name = match kw("state") {
        Some(e) => e.dotted().unwrap_or_else(|| "State".into()),
        None => "State".into(),
    };
    b.g.state_fields = state_fields(cx, &state_name);
    let mut graph = b.g;
    crate::layout::auto_layout(&mut graph);

    let stem = path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()).map(humanize).unwrap_or_else(|| "Imported workflow".into());
    let name = module_docstring(cx).map(|d| d.lines().next().unwrap_or_default().trim().trim_end_matches(':').to_string()).filter(|d| !d.is_empty()).unwrap_or(stem);
    let workspace = path.and_then(|p| p.parent()).and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(str::to_string);
    Some(Ok(Imported { graph, name, workspace, warnings: b.warnings }))
}

/// One decorated function of a functional-API module: `@task` / `@entrypoint`.
struct Decorated {
    /// The Python function name.
    func: String,
    /// The task's name in LangGraph (`@task(name="..")`, else the function name).
    name: String,
    entry: bool,
    def: usize,
}

/// `@task`, `@task(...)`, `@langgraph.func.entrypoint(...)` ... in the decorator lines of a top-level def.
fn decorated(cx: &Cx, src: &str) -> Vec<Decorated> {
    let mut out: Vec<(usize, Decorated)> = vec![];
    for (func, infos) in &cx.defs {
        for (k, d) in infos.iter().enumerate() {
            let at_top = d.span.start == 0 || src[..d.span.start].ends_with('\n');
            let text = &src[d.span.clone()];
            if !at_top || text.starts_with([' ', '\t']) {
                continue;
            }
            for line in text.lines().map(str::trim).take_while(|l| !l.starts_with("def ") && !l.starts_with("async def ")) {
                let Some(dec) = line.strip_prefix('@') else { continue };
                let head = dec.split('(').next().unwrap_or("").trim();
                let last = head.rsplit('.').next().unwrap_or(head);
                if last != "task" && last != "entrypoint" {
                    continue;
                }
                // `name="..."` overrides a task's name
                let name = dec
                    .split_once("name=")
                    .and_then(|(_, r)| {
                        let q = r.chars().next().filter(|c| *c == '"' || *c == '\'')?;
                        r[1..].split(q).next().map(str::to_string)
                    })
                    .filter(|n| last == "task" && !n.is_empty())
                    .unwrap_or_else(|| func.clone());
                out.push((d.span.start, Decorated { func: func.clone(), name, entry: last == "entrypoint", def: k }));
                break;
            }
        }
    }
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, d)| d).collect()
}

/// Where `break` and `continue` left a loop from.
#[derive(Default)]
struct Jumps {
    breaks: Vec<NodeId>,
    continues: Vec<NodeId>,
}

/// The names a statement calls as plain functions (`x(`, not `obj.x(`), each with the place of its `(`.
fn plain_calls(toks: &[Token]) -> impl Iterator<Item = (usize, &str)> {
    (0..toks.len().saturating_sub(1)).filter_map(move |i| {
        let Tok::Name(name) = &toks[i].tok else { return None };
        let plain = i == 0 || match &toks[i - 1].tok {
            Tok::Op(".") => false,
            Tok::Name(k) => k != "def",
            _ => true,
        };
        (toks[i + 1].tok == Tok::Op("(") && plain).then_some((i + 1, name.as_str()))
    })
}

/// The plain functions of the file that lead to a task call, with their body lines: `Flow` follows calls into them.
fn task_helpers(cx: &Cx, tasks: &[(String, NodeId)], decorated: &[Decorated]) -> HashMap<String, Range<usize>> {
    let mut candidates: HashMap<String, Range<usize>> = HashMap::new();
    for (name, infos) in &cx.defs {
        if decorated.iter().any(|d| d.func == *name) {
            continue;
        }
        // not a method: `x()` never means one; of several definitions Python keeps the last
        let function = infos.iter().filter(|d| d.owner.is_none_or(|o| cx.lines[o].first_name() != Some("class"))).max_by_key(|d| d.line);
        if let Some(d) = function {
            candidates.insert(name.clone(), d.body.clone());
        }
    }
    let mut helpers: HashMap<String, Range<usize>> = HashMap::new();
    loop {
        let found: Vec<String> = candidates
            .iter()
            .filter(|(_, body)| (*body).clone().any(|l| plain_calls(&cx.lines[l].toks).any(|(_, f)| helpers.contains_key(f) || tasks.iter().any(|(t, _)| t == f))))
            .map(|(name, _)| name.clone())
            .collect();
        if found.is_empty() {
            return helpers;
        }
        for name in found {
            if let Some(body) = candidates.remove(&name) {
                helpers.insert(name, body);
            }
        }
    }
}

/// What a call in a statement leads to.
#[derive(Clone, Copy)]
enum Callee<'a> {
    Task(NodeId),
    Helper(&'a str),
}

/// How many calls of helper functions one import follows: helpers that call each other multiply without end.
const HELPER_CALLS: usize = 500;

/// Follows an entrypoint's statements, keeping the nodes control can come from (the frontier) and noting an edge for
/// every task call. It reads the shape of the code only: no condition is evaluated.
struct Flow<'a> {
    lines: &'a [Line],
    /// (function name, node) of every task.
    tasks: &'a [(String, NodeId)],
    helpers: &'a HashMap<String, Range<usize>>,
    end: NodeId,
    edges: Vec<(NodeId, NodeId)>,
    /// The helpers being followed, outermost first.
    inside: Vec<&'a str>,
    /// Where the `return`s of the innermost of them leave from.
    returned: Vec<NodeId>,
    /// Helper calls still to follow.
    budget: usize,
}

impl<'a> Flow<'a> {
    fn link(&mut self, from: &[NodeId], to: NodeId) {
        for &f in from {
            if f != to && !self.edges.contains(&(f, to)) {
                self.edges.push((f, to));
            }
        }
    }

    /// The calls of a statement as (callee, is inside `gather(..)`), inner calls first (they run first).
    fn calls(&self, toks: &[Token]) -> Vec<(Callee<'a>, bool)> {
        let close = |open: usize| {
            let mut depth = 0i32;
            for (i, t) in toks.iter().enumerate().skip(open) {
                match t.tok {
                    Tok::Op("(") => depth += 1,
                    Tok::Op(")") => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    return i;
                }
            }
            toks.len()
        };
        let gathers: Vec<(usize, usize)> = (1..toks.len())
            .filter(|&i| toks[i].tok == Tok::Op("(") && matches!(&toks[i - 1].tok, Tok::Name(n) if n == "gather"))
            .map(|i| (i, close(i)))
            .collect();
        let (tasks, helpers) = (self.tasks, self.helpers);
        let mut out: Vec<(usize, Callee<'a>, bool)> = plain_calls(toks)
            .filter_map(|(open, name)| {
                let callee = match tasks.iter().find(|(f, _)| f == name) {
                    Some((_, id)) => Callee::Task(*id),
                    None => Callee::Helper(helpers.get_key_value(name)?.0),
                };
                Some((close(open), callee, gathers.iter().any(|&(a, z)| a < open && open < z)))
            })
            .collect();
        out.sort_by_key(|c| c.0);
        out.into_iter().map(|c| (c.1, c.2)).collect()
    }

    /// Runs one call from `front` and returns where control is afterwards.
    fn call(&mut self, callee: Callee<'a>, front: Vec<NodeId>) -> Vec<NodeId> {
        let name = match callee {
            Callee::Task(id) => {
                self.link(&front, id);
                return vec![id];
            }
            Callee::Helper(name) => name,
        };
        let Some(body) = self.helpers.get(name).cloned() else { return front };
        // a helper that calls itself adds nothing the second time
        if self.inside.contains(&name) || self.budget == 0 {
            return front;
        }
        self.budget -= 1;
        self.inside.push(name);
        let outer = std::mem::take(&mut self.returned);
        let mut out = self.block(body, front, &mut Jumps::default(), self.inside.len());
        for id in std::mem::replace(&mut self.returned, outer) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        self.inside.pop();
        out
    }

    /// Runs the calls of one statement from `front`: one after the other, except those gathered together.
    fn statement(&mut self, toks: &[Token], mut front: Vec<NodeId>) -> Vec<NodeId> {
        let calls = self.calls(toks);
        let mut gathered = false;
        for &(callee, in_gather) in &calls {
            if !in_gather {
                front = self.call(callee, front);
            } else if !gathered {
                gathered = true;
                let mut after = vec![];
                for &(other, _) in calls.iter().filter(|c| c.1) {
                    for id in self.call(other, front.clone()) {
                        if !after.contains(&id) {
                            after.push(id);
                        }
                    }
                }
                front = after;
            }
        }
        front
    }

    /// The tasks a statement calls, directly or through helpers: what a task's own body leads to.
    fn tasks_called(&self, toks: &[Token], seen: &mut HashSet<&'a str>, out: &mut Vec<NodeId>) {
        for (callee, _) in self.calls(toks) {
            match callee {
                Callee::Task(id) => out.push(id),
                Callee::Helper(name) => {
                    if seen.insert(name) {
                        for line in self.helpers.get(name).cloned().unwrap_or(0..0) {
                            self.tasks_called(&self.lines[line].toks, seen, out);
                        }
                    }
                }
            }
        }
    }

    /// The statements of `range` (all at the indentation of its first one, or deeper), from `front`.
    fn block(&mut self, range: std::ops::Range<usize>, mut front: Vec<NodeId>, jumps: &mut Jumps, depth: usize) -> Vec<NodeId> {
        let join = |a: &mut Vec<NodeId>, b: &[NodeId]| {
            for x in b {
                if !a.contains(x) {
                    a.push(*x);
                }
            }
        };
        let mut i = range.start;
        // tasks started one after another without waiting (`a = research(x)`) run side by side
        let mut started: Option<(Vec<NodeId>, Vec<NodeId>)> = None;
        // an `if` chain: the frontier where its next condition is tested, what left its bodies, whether it has an `else`
        let mut chain: Option<(Vec<NodeId>, Vec<NodeId>, bool)> = None;
        while i < range.end {
            let lines = self.lines;
            let line = &lines[i];
            let mut next = i + 1;
            while next < range.end && lines[next].indent > line.indent {
                next += 1;
            }
            let words: Vec<&str> = line.toks.iter().take(2).filter_map(|t| if let Tok::Name(n) = &t.tok { Some(n.as_str()) } else { None }).collect();
            let head = match words.first() {
                Some(&"async") => words.get(1).copied().unwrap_or(""),
                first => first.copied().unwrap_or(""),
            };
            if !matches!(head, "elif" | "else") {
                if let Some((tested, mut left, has_else)) = chain.take() {
                    if !has_else {
                        join(&mut left, &tested);
                    }
                    front = left;
                }
            }
            // the `:` that ends a block's header; a statement after it on the same line is its body
            let mut level = 0i32;
            let colon = line.toks.iter().position(|t| {
                match t.tok {
                    Tok::Op("(" | "[" | "{") => level += 1,
                    Tok::Op(")" | "]" | "}") => level -= 1,
                    _ => {}
                }
                level == 0 && t.tok == Tok::Op(":")
            });
            let is_block = matches!(head, "if" | "elif" | "else" | "for" | "while" | "try" | "except" | "finally" | "with" | "def" | "class");
            let header = if is_block { &line.toks[..colon.unwrap_or(line.toks.len())] } else { &line.toks[..] };
            let waits = line.toks.iter().any(|t| matches!(&t.tok, Tok::Name(n) if n == "await" || n == "result" || n == "return"));
            let future = !is_block && !waits && line.toks.iter().any(|t| t.tok == Tok::Op("=")) && self.calls(&line.toks).iter().any(|c| matches!(c.0, Callee::Task(_)));
            if future {
                let (before, mut all) = started.take().unwrap_or_else(|| (front.clone(), vec![]));
                let after = self.statement(&line.toks, before.clone());
                join(&mut all, &after);
                front = all.clone();
                started = Some((before, all));
                i = next;
                continue;
            }
            started = None;
            // the body: the indented lines, or what follows the colon
            let inline = colon.filter(|&c| is_block && c + 1 < line.toks.len()).map(|c| &line.toks[c + 1..]);
            let body = i + 1..next;
            let run = |flow: &mut Self, from: Vec<NodeId>, jumps: &mut Jumps| match inline {
                Some(toks) => flow.one(toks, from, jumps),
                None => flow.block(body.clone(), from, jumps, depth + 1),
            };
            match head {
                "def" | "class" => {}
                "if" => {
                    let tested = self.statement(header, front.clone());
                    let left = run(self, tested.clone(), jumps);
                    chain = Some((tested, left, false));
                    front = vec![];
                }
                "elif" | "else" if chain.is_some() => {
                    let (tested, mut left, _) = chain.take().unwrap_or_default();
                    let tested = self.statement(header, tested);
                    let out = run(self, tested.clone(), jumps);
                    join(&mut left, &out);
                    chain = Some((tested, left, head == "else"));
                }
                "for" | "while" => {
                    let tested = self.statement(header, front.clone());
                    let mut inner = Jumps::default();
                    let mut out = run(self, tested.clone(), &mut inner);
                    // once more from where an iteration ends, which adds the edges back to the start of the body
                    if depth < 6 {
                        join(&mut out, &inner.continues);
                        let again = if head == "while" { self.statement(header, out.clone()) } else { out.clone() };
                        let second = run(self, again, &mut inner);
                        join(&mut out, &second);
                    }
                    join(&mut out, &tested);
                    join(&mut out, &inner.breaks);
                    front = out;
                }
                // `match` is a soft keyword: only a header with `case` lines under it is one
                "match" if colon.is_some() && lines.get(i + 1).is_some_and(|l| i + 1 < next && l.first_name() == Some("case")) => {
                    let tested = self.statement(&line.toks[..colon.unwrap_or(line.toks.len())], front.clone());
                    front = self.cases(body.clone(), tested, jumps, depth);
                }
                "except" => {
                    let out = run(self, front.clone(), jumps);
                    join(&mut front, &out);
                }
                "try" | "with" | "finally" | "else" => front = run(self, front.clone(), jumps),
                _ => front = self.one(&line.toks, front, jumps),
            }
            i = next;
        }
        if let Some((tested, mut left, has_else)) = chain {
            if !has_else {
                join(&mut left, &tested);
            }
            front = left;
        }
        front
    }

    /// The `case`s of a `match`: each may run from `tested`; without a `case _:` none may.
    fn cases(&mut self, range: Range<usize>, mut tested: Vec<NodeId>, jumps: &mut Jumps, depth: usize) -> Vec<NodeId> {
        let lines = self.lines;
        let (mut out, mut always, mut i) = (vec![], false, range.start);
        while i < range.end {
            let line = &lines[i];
            let mut next = i + 1;
            while next < range.end && lines[next].indent > line.indent {
                next += 1;
            }
            let mut level = 0i32;
            let colon = line.toks.iter().position(|t| {
                match t.tok {
                    Tok::Op("(" | "[" | "{") => level += 1,
                    Tok::Op(")" | "]" | "}") => level -= 1,
                    _ => {}
                }
                level == 0 && t.tok == Tok::Op(":")
            });
            let header = &line.toks[..colon.unwrap_or(line.toks.len())];
            always |= matches!(header, [_, Token { tok: Tok::Name(n), .. }] if n == "_");
            // A guard may call a task before the body runs. When it says no, the next case is tried from after that task.
            let from = self.statement(header, tested.clone());
            for id in &from {
                if !tested.contains(id) {
                    tested.push(*id);
                }
            }
            let inline = colon.filter(|c| c + 1 < line.toks.len()).map(|c| &line.toks[c + 1..]);
            let left = match inline {
                Some(toks) => self.one(toks, from, jumps),
                None => self.block(i + 1..next, from, jumps, depth + 1),
            };
            for id in left {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            i = next;
        }
        if !always {
            for id in tested {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// A simple statement: its calls, then where `return`, `raise`, `break` and `continue` send control.
    fn one(&mut self, toks: &[Token], front: Vec<NodeId>, jumps: &mut Jumps) -> Vec<NodeId> {
        let front = self.statement(toks, front);
        match toks.first().map(|t| &t.tok) {
            Some(Tok::Name(n)) if n == "return" && self.inside.is_empty() => {
                let end = self.end;
                self.link(&front, end);
            }
            // a helper's `return` goes back to its caller
            Some(Tok::Name(n)) if n == "return" => self.returned.extend(front),
            Some(Tok::Name(n)) if n == "break" => jumps.breaks.extend(front),
            Some(Tok::Name(n)) if n == "continue" => jumps.continues.extend(front),
            Some(Tok::Name(n)) if n == "raise" => {}
            _ => return front,
        }
        vec![]
    }
}

/// A module written with LangGraph's functional API: the `@entrypoint` becomes Start, every `@task` a node, and the
/// entrypoint's calls, branches and loops become dynamic edges (`Flow`). A read-only picture: warnings say so, and Export writes a StateGraph, not this form.
fn import_functional(cx: &Cx, src: &str, path: Option<&Path>) -> Option<Result<Imported, String>> {
    let found = decorated(cx, src);
    let entries: Vec<&Decorated> = found.iter().filter(|d| d.entry).collect();
    let tasks: Vec<&Decorated> = found.iter().filter(|d| !d.entry).collect();
    let entry = entries.first()?;
    let info = &cx.defs[&entry.func][entry.def];
    let ln = line_no(src, info.span.start);
    let mut b = B {
        cx,
        at: info.line,
        g: Graph::default(),
        by_key: HashMap::new(),
        idents: HashSet::new(),
        incoming: HashMap::new(),
        warnings: vec![],
        nodes_src: HashMap::new(),
        inferred_agents: vec![],
        routers_src: HashMap::new(),
        routers_seen: HashMap::new(),
        router_count: 0,
        dynamic: vec![],
    };
    b.warnings.push(format!(
        "line {ln}: this file uses LangGraph's functional API (`@entrypoint` / `@task`), not `StateGraph`. It is shown as a picture: tasks are nodes and dashed edges follow the calls, with the entrypoint's branches and loops (their conditions are Python code and are not shown). Export writes a StateGraph, not this file's form."
    ));
    for extra in &entries[1..] {
        b.warn(line_no(src, cx.defs[&extra.func][extra.def].span.start), format!("another `@entrypoint` (`{}`) was ignored: one workflow per import", extra.func));
    }
    let mut ids: Vec<(String, NodeId)> = vec![];
    for t in &tasks {
        let def = &cx.defs[&t.func][t.def];
        let text = &src[def.span.clone()];
        let ident = b.unique_ident(&t.name);
        let id = b.g.push_node(infer_kind(&t.name, "", text), humanize(&t.name), ident, vec![]);
        b.by_key.insert(t.name.clone(), id);
        ids.push((t.func.clone(), id));
    }
    let start = b.endpoint(START_KEY);
    let end = b.endpoint(END_KEY);

    // the entrypoint's control flow, then the tasks each task calls itself
    let helpers = task_helpers(cx, &ids, &found);
    let mut flow = Flow { lines: &cx.lines, tasks: &ids, helpers: &helpers, end, edges: vec![], inside: vec![], returned: vec![], budget: HELPER_CALLS };
    let mut jumps = Jumps::default();
    let last = flow.block(info.body.clone(), vec![start], &mut jumps, 0);
    flow.link(&last, end);
    for (t, (_, id)) in tasks.iter().zip(&ids) {
        let (mut seen, mut called) = (HashSet::new(), vec![]);
        for line in cx.defs[&t.func][t.def].body.clone() {
            flow.tasks_called(&cx.lines[line].toks, &mut seen, &mut called);
        }
        for sub in called {
            flow.link(&[*id], sub);
        }
    }
    if flow.budget == 0 {
        b.warn(ln, format!("helper functions call each other too often to follow (over {HELPER_CALLS} calls): some edges may be missing"));
    }
    for (from, to) in std::mem::take(&mut flow.edges) {
        b.add_edge(from, 0, to, EdgeKind::Dynamic);
    }
    for (t, (_, id)) in tasks.iter().zip(&ids) {
        if !b.g.edges.iter().any(|e| e.to == *id) {
            let def = &cx.defs[&t.func][t.def];
            b.warn(line_no(src, def.span.start), format!("task `{}` is never called by the entrypoint `{}`; it is shown without edges", t.name, entry.func));
        }
    }
    if tasks.is_empty() {
        b.warn(ln, format!("the entrypoint `{}` calls no `@task`: there is nothing to draw but Start and End", entry.func));
    }
    let mut graph = b.g;
    graph.original = Some(std::sync::Arc::new(Original { path: path.map(Path::to_path_buf), source: src.to_string() }));
    crate::layout::auto_layout(&mut graph);
    let stem = path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()).map(humanize).unwrap_or_else(|| humanize(&entry.func));
    let name = module_docstring(cx)
        .map(|d| d.lines().next().unwrap_or_default().split(':').next().unwrap_or_default().trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or(stem);
    let workspace = path.and_then(|p| p.parent()).and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(str::to_string);
    Some(Ok(Imported { graph, name, workspace, warnings: b.warnings }))
}

pub fn import_python(src: &str, path: Option<&Path>) -> Result<Imported, String> {
    let cx = Cx::new(src);
    if cx.lines.is_empty() {
        return Err("The file is empty.".into());
    }

    // ---- find graph builders ----
    let mut groups: Vec<Group> = vec![];
    let mut index: HashMap<(Option<usize>, String), usize> = HashMap::new();
    for i in 0..cx.lines.len() {
        let Some(Stmt::Assign { target, value }) = parse_stmt(src, &cx.lines[i]) else { continue };
        let (root, links) = flatten_chain(&value);
        if let Some(state_arg) = ctor_state_arg(&root) {
            let key = (cx.scope_of(&target, i), target.clone());
            index.insert(key, groups.len());
            groups.push(Group {
                key: target,
                ctor_line: i,
                state_arg,
                compiles: links.iter().filter(|l| l.method == "compile").cloned().collect(),
                ctor_chain: links.into_iter().filter(|l| l.method != "compile").collect(),
                wiring: vec![],
                compile_lines: vec![],
                mixed: false,
                unknown: vec![],
            });
        }
    }
    if groups.is_empty() {
        return import_workflow_framework(&cx, src, path).or_else(|| import_functional(&cx, src, path)).unwrap_or_else(|| {
            Err("No LangGraph graph builder found. Looked for `StateGraph(...)`, for `Workflow(agents=[...], routes={...})` and for an `@entrypoint` function.".into())
        });
    }
    for i in 0..cx.lines.len() {
        let Some(stmt) = parse_stmt(src, &cx.lines[i]) else { continue };
        let value = match stmt {
            Stmt::Assign { value, .. } | Stmt::Value(value) => value,
        };
        let (root, links) = flatten_chain(&value);
        if links.is_empty() || ctor_state_arg(&root).is_some() {
            continue;
        }
        let Some(recv) = root.dotted() else { continue };
        let gi = index
            .get(&(cx.scope_of(&recv, i), recv.clone()))
            .or_else(|| index.get(&(None, recv.clone())))
            .copied();
        let Some(gi) = gi else { continue };
        let g = &mut groups[gi];
        let has_compile = links.iter().any(|l| l.method == "compile");
        g.compiles.extend(links.iter().filter(|l| l.method == "compile").cloned());
        let has_wiring = links.iter().any(|l| WIRING.contains(&l.method.as_str()));
        if has_compile && has_wiring {
            g.mixed = true;
        }
        if has_compile && !has_wiring {
            g.compile_lines.push(i);
        }
        for l in &links {
            if !WIRING.contains(&l.method.as_str()) && l.method != "compile" {
                g.unknown.push((i, l.method.clone()));
            }
        }
        if has_wiring {
            let wl: Vec<Link> = links.iter().filter(|l| WIRING.contains(&l.method.as_str())).cloned().collect();
            g.wiring.push((i, wl));
        }
    }

    // choose the busiest builder
    let n_calls = |g: &Group| g.ctor_chain.len() + g.wiring.iter().map(|w| w.1.len()).sum::<usize>();
    let mut best = 0;
    for (i, g) in groups.iter().enumerate() {
        if n_calls(g) > n_calls(&groups[best]) {
            best = i;
        }
    }
    let group = &groups[best];
    if n_calls(group) == 0 {
        return Err(format!(
            "Found `{} = StateGraph(...)` but no add_node / add_edge calls on it.",
            group.key
        ));
    }

    let mut b = B {
        cx: &cx,
        at: group.ctor_line,
        g: Graph::default(),
        by_key: HashMap::new(),
        idents: HashSet::new(),
        incoming: HashMap::new(),
        warnings: vec![],
        nodes_src: HashMap::new(),
        inferred_agents: vec![],
        routers_src: HashMap::new(),
        routers_seen: HashMap::new(),
        router_count: 0,
        dynamic: vec![],
    };
    if groups.len() > 1 {
        b.warnings.push(format!(
            "Found {} graph builders; imported `{}` ({} builder calls). The others were ignored.",
            groups.len(),
            group.key,
            n_calls(group)
        ));
    }
    for (line, m) in &group.unknown {
        b.warn(line + 1, format!("`{m}` isn't supported and was ignored"));
    }

    // ordered (line, link) list: constructor chain first
    let mut ordered: Vec<(usize, Link)> = vec![];
    for l in &group.ctor_chain {
        ordered.push((group.ctor_line, l.clone()));
    }
    for (li, links) in &group.wiring {
        match loop_rows(&cx, src, *li) {
            // a loop over a literal list: the calls once per item, with the loop's names replaced
            Some(rows) => {
                for row in rows {
                    ordered.extend(links.iter().map(|l| (*li, bind_link(l, &row))));
                }
            }
            None => ordered.extend(links.iter().map(|l| (*li, l.clone()))),
        }
    }
    let line_of = |li: usize| line_no(src, cx.lines[li].span.start);

    // ---- pass 1: nodes ----
    let mut sequences: Vec<(usize, Vec<String>)> = vec![];
    for (li, l) in &ordered {
        b.at = *li;
        match l.method.as_str() {
            "add_node" => b.register_add_node(l, src, line_of(*li)),
            "add_sequence" => {
                let keys = b.register_sequence(l, line_of(*li));
                sequences.push((*li, keys));
            }
            _ => {}
        }
    }

    // ---- pass 2: edges ----
    let mut seq_iter = sequences.into_iter();
    for (li, l) in &ordered {
        let ln = line_of(*li);
        b.at = *li;
        match l.method.as_str() {
            "add_sequence" => {
                if let Some((_, keys)) = seq_iter.next() {
                    for w in keys.windows(2) {
                        let (a, c) = (b.endpoint(&w[0]), b.endpoint(&w[1]));
                        b.add_edge(a, 0, c, EdgeKind::Static);
                    }
                }
            }
            "add_edge" => {
                let (Some(a), Some(c)) = (l.args.first().or_else(|| l.kwargs.iter().find(|(k, _)| k == "start_key").map(|(_, v)| v)), l.args.get(1).or_else(|| l.kwargs.iter().find(|(k, _)| k == "end_key").map(|(_, v)| v))) else {
                    b.warn(ln, "add_edge without two arguments was skipped");
                    continue;
                };
                let starts = b.keys_of(a);
                let ends = b.keys_of(c);
                if starts.is_empty() || ends.is_empty() {
                    b.warn(ln, "add_edge with a non-literal node name was skipped");
                    continue;
                }
                let kind = if matches!(a, Expr::List(_) | Expr::Tuple(_)) && starts.len() > 1 {
                    EdgeKind::Join
                } else {
                    EdgeKind::Static
                };
                for e in &ends {
                    for s in &starts {
                        let (from, to) = (b.endpoint(s), b.endpoint(e));
                        b.add_edge(from, 0, to, kind);
                    }
                }
            }
            "set_entry_point" => match l.args.first().and_then(|a| b.cx.resolve_str(a)) {
                Some(k) => {
                    let (s, e) = (b.endpoint(START_KEY), b.endpoint(&k));
                    b.add_edge(s, 0, e, EdgeKind::Static);
                }
                None => b.warn(ln, "set_entry_point with a non-literal name was skipped"),
            },
            "set_finish_point" => match l.args.first().and_then(|a| b.cx.resolve_str(a)) {
                Some(k) => {
                    let (s, e) = (b.endpoint(&k), b.endpoint(END_KEY));
                    b.add_edge(s, 0, e, EdgeKind::Static);
                }
                None => b.warn(ln, "set_finish_point with a non-literal name was skipped"),
            },
            "add_conditional_edges" => {
                let kw = |n: &str| l.kwargs.iter().find(|(k, _)| k == n).map(|(_, v)| v);
                let source = l.args.first().or(kw("source"));
                let path = l.args.get(1).or(kw("path"));
                let map = l.args.get(2).or(kw("path_map"));
                match (source.and_then(|s| b.cx.resolve_str(s)), path) {
                    (Some(sk), Some(path)) => {
                        let sid = b.endpoint(&sk);
                        b.conditional(sid, path, map, ln);
                    }
                    _ => b.warn(ln, "add_conditional_edges with a non-literal source was skipped"),
                }
            }
            "set_conditional_entry_point" => {
                let kw = |n: &str| l.kwargs.iter().find(|(k, _)| k == n).map(|(_, v)| v);
                let path = l.args.first().or(kw("path"));
                let map = l.args.get(1).or(kw("path_map"));
                if let Some(path) = path {
                    let sid = b.endpoint(START_KEY);
                    b.conditional(sid, path, map, ln);
                }
            }
            _ => {}
        }
    }

    // ---- pass 3: dynamic (run-time) edges ----
    let dynamic = std::mem::take(&mut b.dynamic);
    for (from, targets) in dynamic {
        for t in targets {
            let known = b.by_key.get(&t).copied().or_else(|| (t == END_KEY).then(|| b.endpoint(END_KEY)));
            let Some(to) = known else { continue };
            if to == from || b.g.edges.iter().any(|e| e.from == from && e.to == to) {
                continue;
            }
            b.add_edge(from, 0, to, EdgeKind::Dynamic);
        }
    }

    // ---- state schema, names ----
    let state_name = group.state_arg.clone().unwrap_or_else(|| "State".into());
    b.g.state_fields = state_fields(&cx, &state_name);

    for l in &group.compiles {
        b.compile_options(l);
    }
    b.model_steps();
    let breakpoints = breakpoints_of(&b.g);

    // ---- provenance ----
    let ctor_indent = cx.lines[group.ctor_line].indent;
    let mut blocker: Option<String> = None;
    if !group.ctor_chain.is_empty() {
        blocker = Some("the graph is built in one chained statement".into());
    } else if group.mixed {
        blocker = Some("builder calls and compile() share a statement".into());
    } else if group.wiring.is_empty() {
        blocker = Some("there are no builder statements to replace".into());
    } else if group.wiring.iter().any(|(li, _)| cx.lines[*li].indent != ctor_indent) {
        blocker = Some("builder calls are nested inside a loop or condition".into());
    } else if group.wiring.iter().any(|(li, _)| *li < group.ctor_line) {
        blocker = Some("builder calls appear before the graph is created".into());
    }
    let wiring: Vec<Range<usize>> = group.wiring.iter().map(|(li, _)| cx.lines[*li].span.clone()).collect();
    let indent = group
        .wiring
        .last()
        .map(|(li, _)| {
            let l = &cx.lines[*li];
            src[l.span.start..l.toks[0].span.start].to_string()
        })
        .unwrap_or_default();
    let mut k = group.ctor_line;
    while k > 0 && cx.lines[k].indent > 0 {
        k -= 1;
    }
    while k > 0
        && cx.lines[k - 1].indent == 0
        && matches!(cx.lines[k - 1].toks.first().map(|t| &t.tok), Some(Tok::Op("@")))
    {
        k -= 1;
    }
    let defs_at = cx.lines[k].span.start;
    let mentions = |name: &str| {
        cx.lines
            .iter()
            .flat_map(|l| l.toks.iter())
            .any(|t| matches!(&t.tok, Tok::Name(n) if n == name))
    };
    let (uses_start, uses_end) = (mentions("START"), mentions("END"));

    let prov = Provenance {
        path: path.map(Path::to_path_buf),
        source: src.to_string(),
        builder: group.key.clone(),
        state_name,
        wiring,
        indent,
        defs_at,
        blocker,
        breakpoints,
        nodes: b.nodes_src.clone(),
        routers: b.routers_src.clone(),
        uses_start,
        uses_end,
        module_level: ctor_indent == 0,
    };

    let mut graph = b.g;
    graph.provenance = Some(Box::new(prov));
    crate::layout::auto_layout(&mut graph);

    let stem = path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(humanize)
        .unwrap_or_else(|| "Imported workflow".into());
    let name = module_docstring(&cx).unwrap_or(stem);
    let workspace = path
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .map(str::to_string);

    Ok(Imported {
        graph,
        name,
        workspace,
        warnings: b.warnings,
    })
}

/// A worker-input expression as the inspector writes it: `state["x"]` back to `state.x`, `_status(` to `status(`
/// (the reverse of `nodegen::py_expr`).
fn payload_expr(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(at) = rest.find("state[\"") {
        let after = &rest[at + 7..];
        match after.split_once("\"]") {
            Some((key, tail)) if crate::model::is_py_ident(key) => {
                out.push_str(&rest[..at]);
                out.push_str("state.");
                out.push_str(key);
                rest = tail;
            }
            _ => {
                out.push_str(&rest[..at + 7]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("_status(", "status(")
}

/// `lambda state: {"a": ["a:x", "a:y"], "b": ["b"]}[router(state)]` (`export::fan_out_lambda`): the router expression
/// and, per branch it returns, the path_map keys it fans out to. Anything else: None.
/// Per branch a router returns, the path_map keys it fans out to.
type FanOut = Vec<(String, Vec<String>)>;

fn fan_out_path(path: &Expr) -> Option<(Expr, FanOut)> {
    let Expr::Other(raw) = path else { return None };
    let rest = raw.trim().strip_prefix("lambda")?;
    let (param, body) = rest.split_once(':')?;
    let param = param.trim();
    let mut toks = pysrc::lex(body);
    toks.retain(|t| !matches!(t.tok, pysrc::Tok::Newline));
    // one branch: `{..}[router(state)]`; several: `sum(map({..}.get, router(state)), [])`
    let (table, call) = match pysrc::parse_expr(body, &toks)? {
        Expr::Subscript(table, call) => (*table, *call),
        Expr::Call { func, mut args, .. } if func.last_name() == Some("sum") && args.len() == 2 => {
            let Expr::Call { func, mut args, .. } = args.swap_remove(0) else { return None };
            if func.last_name() != Some("map") || args.len() != 2 {
                return None;
            }
            let call = args.pop()?;
            let Expr::Attr(table, get) = args.pop()? else { return None };
            if get != "get" {
                return None;
            }
            (*table, call)
        }
        _ => return None,
    };
    let (Expr::Dict(pairs), Expr::Call { func, args, .. }) = (table, call) else { return None };
    if !matches!(args.as_slice(), [Expr::Name(a)] if a == param) {
        return None;
    }
    let mut lists = vec![];
    for (k, v) in pairs {
        let (Expr::Str(branch), Expr::List(items)) = (k, v) else { return None };
        let keys = items.into_iter().map(|i| if let Expr::Str(s) = i { Some(s) } else { None }).collect::<Option<Vec<_>>>()?;
        lists.push((branch, keys));
    }
    Some((*func, lists))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export;

    const REACT: &str = include_str!("../fixtures/react_agent.py");
    const CHAINED: &str = include_str!("../fixtures/chained.py");
    const COMMAND: &str = include_str!("../fixtures/command_routing.py");
    const FUNCTION: &str = include_str!("../fixtures/function_builder.py");
    const FANOUT: &str = include_str!("../fixtures/fanout_join.py");
    const BRANCH_FAN_OUT: &str = include_str!("../fixtures/branch_fan_out.py");
    const MAP_REDUCE: &str = include_str!("../fixtures/map_reduce.py");
    const COMMAND_AUTHORING: &str = include_str!("../fixtures/command_authoring.py");
    const SUBGRAPH: &str = include_str!("../fixtures/subgraph_compiled.py");
    const FUNCTIONAL: &str = include_str!("../fixtures/functional_api.py");
    const FUNCTIONAL_HELPERS: &str = include_str!("../fixtures/functional_helpers.py");
    const LITERAL: &str = include_str!("../fixtures/literal_router.py");
    const SEQUENCE: &str = include_str!("../fixtures/sequence_and_class.py");
    const SAME_NAME: &str = include_str!("../fixtures/same_name_functions.py");
    /// What Graphelier's own Export wrote earlier: must come back with names, kinds and routing intact.
    const TRIAGE: &str = include_str!("../fixtures/support_ticket_triage.py");

    fn imp(src: &str) -> Imported {
        import_python(src, None).expect("imports")
    }

    fn flat_edges(g: &Graph) -> Vec<(String, String, EdgeKind)> {
        let name = |id| {
            let n = g.node(id).unwrap();
            match n.kind {
                Kind::Start => "START".to_string(),
                Kind::End => "END".to_string(),
                _ => n.ident.clone(),
            }
        };
        let mut v = vec![];
        for e in &g.edges {
            if g.node(e.from).unwrap().kind == Kind::Conditional {
                continue;
            }
            if g.node(e.to).unwrap().kind == Kind::Conditional {
                for o in g.edges.iter().filter(|o| o.from == e.to) {
                    v.push((name(e.from), name(o.to), EdgeKind::Static));
                }
            } else {
                v.push((name(e.from), name(e.to), e.kind));
            }
        }
        v.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        v
    }

    fn has(g: &Graph, a: &str, b: &str) -> bool {
        flat_edges(g).iter().any(|(x, y, _)| x == a && y == b)
    }

    const FRAMEWORK: &str = include_str!("../fixtures/workflow_object.py");

    #[test]
    fn workflow_object_is_read_as_a_graph() {
        let imp = import_python(FRAMEWORK, None).unwrap();
        let g = &imp.graph;
        let ident = |id| g.node(id).unwrap().ident.clone();
        let has = |a: &str, b: &str| g.edges.iter().any(|e| ident(e.from) == a && ident(e.to) == b);
        assert!(g.nodes.iter().any(|n| n.ident == "finalize" && n.kind == Kind::Agent), "node= overrides name=");
        assert!(g.nodes.iter().any(|n| n.ident == "test_automator" && n.kind == Kind::Agent), "agents with lambdas are found");
        assert!(has("__start__", "preflight"));
        assert!(g.edges.iter().any(|e| ident(e.from) == "__start__" && ident(e.to) == "developer" && e.kind == EdgeKind::Dynamic));
        assert!(has("after_tests", "code_reviewer") && has("after_tests", "developer"));
        assert!(has("finalize", "__end__"));
        assert!(g.provenance.is_none());
        assert!(imp.warnings.iter().any(|w| w.contains("Workflow(")));
        assert_eq!(imp.warnings.len(), 1, "{:?}", imp.warnings);
    }

    #[test]
    fn no_builder_gives_a_helpful_error() {
        let err = import_python("x = 1\nprint(x)\n", None).err().unwrap();
        assert!(err.contains("StateGraph") && err.contains("Workflow"), "{err}");
    }

    #[test]
    fn humanize_names() {
        assert_eq!(humanize("priority_agent"), "Priority agent");
        assert_eq!(humanize("callLLM"), "Call LLM");
        assert_eq!(humanize("__start__"), "Start");
        assert_eq!(humanize("a"), "A");
    }

    #[test]
    fn react_agent_with_tools_condition() {
        let i = imp(REACT);
        let g = &i.graph;
        assert!(has(g, "START", "chatbot") && has(g, "tools", "chatbot"));
        assert!(has(g, "chatbot", "tools") && has(g, "chatbot", "END"));
        assert_eq!(g.nodes.iter().filter(|n| n.kind == Kind::Conditional).count(), 1);
        assert_eq!(g.state_fields.len(), 1);
        let kind = |ident: &str| g.nodes.iter().find(|n| n.ident == ident).unwrap().kind;
        assert_eq!((kind("chatbot"), kind("tools")), (Kind::Model, Kind::ToolNode), "the drawn agent loop");
    }

    /// The loop Graphelier exports for its Model and Tool node types imports back as those types.
    #[test]
    fn an_exported_agent_loop_imports_back() {
        let src = "from typing import TypedDict\nfrom langgraph.graph import END, START, StateGraph\nfrom langgraph.prebuilt import ToolNode\n\n\nclass State(TypedDict):\n    messages: list\n\n\ndef think(state: State) -> dict:\n    \"\"\"Think (Model)\"\"\"\n    return {}\n\n\nrun = ToolNode([])\n\nbuilder = StateGraph(State)\nbuilder.add_node(\"think\", think)\nbuilder.add_node(\"act\", run)\nbuilder.add_edge(START, \"think\")\nbuilder.add_edge(\"think\", \"act\")\nbuilder.add_edge(\"act\", END)\napp = builder.compile()\n";
        let g = imp(src).graph;
        let kind = |ident: &str| g.nodes.iter().find(|n| n.ident == ident).unwrap().kind;
        assert_eq!((kind("think"), kind("act")), (Kind::Model, Kind::ToolNode));
    }

    #[test]
    fn chained_builder_calls() {
        let g = imp(CHAINED).graph;
        for (a, b) in [("START", "load"), ("load", "summarize"), ("summarize", "publish"), ("publish", "cleanup"), ("cleanup", "END")] {
            assert!(has(&g, a, b), "{a}->{b}");
        }
    }

    #[test]
    fn command_goto_becomes_dynamic_edges() {
        let g = imp(COMMAND).graph;
        let dynamic: Vec<_> = flat_edges(&g).into_iter().filter(|e| e.2 == EdgeKind::Dynamic).collect();
        assert_eq!(dynamic.len(), 3, "{dynamic:?}");
        assert!(has(&g, "worker", "planner"), "loops are kept");
    }

    #[test]
    fn constants_and_function_scoped_builder() {
        let g = imp(FUNCTION).graph;
        assert!(has(&g, "check_stock", "ship_order") && has(&g, "check_stock", "backorder"));
        let router = g.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert_eq!(router.rules.len(), 2);
        assert_eq!(router.rules[0].name, "yes");
        assert_eq!(router.rules[0].expr.as_deref(), Some("state.in_stock"));
        assert!(router.rules[1].expr.is_none(), "last branch is the default");
    }

    #[test]
    fn list_start_is_a_join() {
        let g = imp(FANOUT).graph;
        let joins = flat_edges(&g).into_iter().filter(|e| e.2 == EdgeKind::Join).count();
        assert_eq!(joins, 2);
        assert_eq!(g.nodes.iter().find(|n| n.ident == "combine").unwrap().kind, Kind::Merge);
    }

    #[test]
    fn literal_annotation_gives_the_branches() {
        let i = imp(LITERAL);
        let router = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert_eq!(router.rules.len(), 3);
        assert!(router.rules[0].expr.as_deref().is_some_and(|e| e.contains("state.kind")));
        // the edges added in its `for` loop over a literal tuple are read too
        assert!(["handle_a", "handle_b", "handle_other"].iter().all(|n| has(&i.graph, n, "END")), "{:?}", i.warnings);
    }

    #[test]
    fn add_sequence_links_in_order() {
        let g = imp(SEQUENCE).graph;
        assert!(has(&g, "a", "b") && has(&g, "b", "c") && has(&g, "START", "a") && has(&g, "c", "END"));
    }

    /// An export where agents trim side by side imports back with the standard `messages` type: the reducer is
    /// Graphelier's own and is written again where it is needed.
    #[test]
    fn the_tolerant_history_reducer_imports_as_the_standard_messages_type() {
        use crate::model::{Graph, MESSAGES_TYPE};
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
        for name in ["left", "right"] {
            let id = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
            let n = g.node_mut(id).unwrap();
            (n.ident, n.name) = (name.into(), name.into());
            n.cfg.model = "openai:x".into();
            n.cfg.output_key = format!("{name}_out");
            n.cfg.use_history = true;
            assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
        }
        let code = export::langgraph_python(&g, "Beside");
        assert!(code.contains("_add_messages]"), "{code}");
        let back = imp(&code).graph;
        assert!(back.all_state_fields().contains(&("messages".into(), MESSAGES_TYPE.into())), "{:?}", back.state_fields);
    }

    #[test]
    fn its_own_export_round_trips() {
        let i = imp(TRIAGE);
        let kinds: Vec<_> = i.graph.nodes.iter().map(|n| (n.ident.as_str(), n.kind)).collect();
        assert!(kinds.contains(&("priority_agent", Kind::Agent)) && kinds.contains(&("collect_response", Kind::Merge)));
        let router = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert_eq!(router.rules[0].expr.as_deref(), Some("state.priority == \"high\""));
    }

    /// A router branch with two destinations (`Graph::connect_also`) exports as a lambda over the router and imports
    /// back to the same branch with both destinations; the re-import exports byte-identically.
    #[test]
    fn a_branch_with_several_destinations_round_trips() {
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let route = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        g.node_mut(route).unwrap().ident = "route".into();
        g.node_mut(route).unwrap().rules[0].expr = Some("state.input == \"both\"".into());
        let mut ids = vec![];
        for name in ["left", "right", "solo"] {
            let id = g.add_node(Kind::UpdateState, egui::pos2(0.0, 200.0));
            let n = g.node_mut(id).unwrap();
            n.ident = name.into();
            n.cfg.updates = vec![(format!("{name}_done"), "True".into())];
            assert!(g.connect(id, 0, end, 0));
            ids.push(id);
        }
        assert!(g.connect(start, 0, route, 0));
        assert!(g.connect(route, 0, ids[0], 0) && g.connect_also(route, 0, ids[1], 0));
        assert!(g.connect(route, 1, ids[2], 0) && g.connect_also(route, 1, end, 0));
        assert_eq!(g.targets(route, 0), [ids[0], ids[1]]);
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let code = export::langgraph_python(&g, "Fan");
        assert!(
            code.contains(r#"graph.add_conditional_edges(START, lambda state: {"branch_1": ["branch_1:left", "branch_1:right"], "default": ["default:solo", "default:__end__"]}[route(state)], {"branch_1:left": "left", "branch_1:right": "right", "default:solo": "solo", "default:__end__": END})"#),
            "{code}"
        );
        let i = imp(&code);
        let r = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert_eq!(r.rules.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["branch_1", "default"], "{:?}", i.warnings);
        assert_eq!(r.rules[0].expr.as_deref(), Some("state.input == \"both\""));
        let names = |port| i.graph.targets(r.id, port).iter().map(|t| i.graph.node(*t).unwrap().ident.clone()).collect::<Vec<_>>();
        assert_eq!(names(0), ["left", "right"]);
        assert_eq!(names(1).len(), 2);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let p = i.graph.provenance.as_deref().unwrap();
        assert_eq!(export::patch(&i.graph, p).unwrap(), code, "an untouched re-import exports identically");
    }

    /// A "for each item" router exports as `_send_each(..) or "<default>"` and imports back as the same map router
    /// (keys, branches, destinations), which exports byte-identically.
    #[test]
    fn a_map_router_round_trips() {
        let (g, _, _) = crate::model::map_sample();
        let code = export::langgraph_python(&g, "Map");
        assert!(code.contains("def split(state: State):\n    \"\"\"Split\"\"\"\n    return _send_each(state, \"docs\", \"doc\", [\"shout\"]) or \"none\"\n"), "{code}");
        assert!(code.contains("def _send_each(") && code.contains("from langgraph.types import Send"), "{code}");
        assert!(code.contains(r#"graph.add_conditional_edges(START, split, {"each_doc": "shout", "none": "nothing"})"#), "{code}");
        let i = imp(&code);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let r = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert!(r.maps(), "{:?}", r.cfg.map_over);
        assert_eq!((r.cfg.map_over.as_str(), r.cfg.map_as.as_str()), ("docs", "doc"));
        assert_eq!(r.rules.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["each_doc", "none"]);
        let names = |port| i.graph.targets(r.id, port).iter().map(|t| i.graph.node(*t).unwrap().ident.clone()).collect::<Vec<_>>();
        assert_eq!((names(0), names(1)), (vec!["shout".to_string()], vec!["nothing".to_string()]));
        assert!(!i.graph.edges.iter().any(|e| e.kind == EdgeKind::Dynamic), "no dashed extra edges");
        assert_eq!(export::patch(&i.graph, i.graph.provenance.as_deref().unwrap()).unwrap(), code);
    }

    /// Graphelier's export of Command routing and a handoff imports back with the routes and the handoff as dashed (dynamic)
    /// edges, the nodes' kinds from their docstrings, and re-exports byte-identically; the code it exports for the same
    /// graph is the fixture.
    #[test]
    fn command_routing_and_handoffs_import_back() {
        let (g, _, _) = crate::model::command_sample();
        assert_eq!(export::langgraph_python(&g, "Command routing and handoffs"), COMMAND_AUTHORING, "the fixture is what Graphelier exports");
        let i = imp(COMMAND_AUTHORING);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let id = |s: &str| i.graph.nodes.iter().find(|n| n.ident == s).unwrap();
        assert_eq!((id("planner").kind, id("writer").kind), (Kind::UpdateState, Kind::Agent));
        let dynamic: Vec<(String, String)> = i
            .graph
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Dynamic)
            .map(|e| (i.graph.node(e.from).unwrap().ident.clone(), i.graph.node(e.to).unwrap().ident.clone()))
            .collect();
        for (a, b) in [("planner", "reviewer"), ("planner", "worker"), ("writer", "editor")] {
            assert!(dynamic.contains(&(a.into(), b.into())), "{a} -> {b}: {dynamic:?}");
        }
        assert!(i.graph.issues().is_empty(), "{:?}", i.graph.issues());
    }

    #[test]
    fn the_fan_out_fixture_imports_with_both_destinations_on_one_branch() {
        let i = imp(BRANCH_FAN_OUT);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        let r = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert_eq!(r.rules[0].expr.as_deref(), Some("state.input == \"both\""));
        let names: Vec<_> = i.graph.targets(r.id, 0).iter().map(|t| i.graph.node(*t).unwrap().ident.clone()).collect();
        assert_eq!(names, ["left", "right"]);
        assert_eq!(i.graph.targets(r.id, 1).len(), 1);
    }

    #[test]
    fn a_functional_api_module_imports_as_a_picture_of_its_tasks() {
        let i = imp(FUNCTIONAL);
        assert_eq!(i.name, "Research brief");
        let idents: Vec<&str> = i.graph.nodes.iter().filter(|n| !matches!(n.kind, Kind::Start | Kind::End)).map(|n| n.ident.as_str()).collect();
        assert_eq!(idents, ["research", "draft_report", "review", "archive"], "@task(name=..) names the task");
        let id = |k: &str| i.graph.nodes.iter().find(|n| n.ident == k || (k == "start" && n.kind == Kind::Start) || (k == "end" && n.kind == Kind::End)).unwrap().id;
        let chain: Vec<(NodeId, NodeId)> = i.graph.edges.iter().map(|e| (e.from, e.to)).collect();
        let (start, research, draft, review, end) = (id("start"), id("research"), id("draft_report"), id("review"), id("end"));
        // the loop goes back from `write` to `review`; it ends by `break` (after review) or when it has run out
        assert_eq!(chain, vec![(start, research), (research, draft), (draft, review), (review, draft), (draft, end), (review, end)], "the calls with the loop");
        assert!(i.graph.edges.iter().all(|e| e.kind == EdgeKind::Dynamic), "dashed: the order is Python code");
        assert!(i.warnings.iter().any(|w| w.contains("functional API")), "{:?}", i.warnings);
        assert!(i.warnings.iter().any(|w| w.contains("task `archive` is never called")), "{:?}", i.warnings);
        // a module with no entrypoint is still an error, not an empty graph
        assert!(import_python("from langgraph.func import task\n\n@task\ndef a(x):\n    return x\n", None).is_err());
    }

    /// The edges of an imported picture as "from>to", sorted, with "start" and "end" for the endpoints.
    fn picture(i: &Imported) -> Vec<String> {
        let name = |id: NodeId| {
            i.graph.node(id).map_or_else(String::new, |n| match n.kind {
                Kind::Start => "start".to_string(),
                Kind::End => "end".to_string(),
                _ => n.ident.clone(),
            })
        };
        let mut edges: Vec<String> = i.graph.edges.iter().map(|e| format!("{}>{}", name(e.from), name(e.to))).collect();
        edges.sort();
        edges
    }

    fn sorted(mut edges: Vec<&str>) -> Vec<&str> {
        edges.sort_unstable();
        edges
    }

    #[test]
    fn a_functional_picture_follows_match_blocks_and_helper_functions() {
        let i = imp(FUNCTIONAL_HELPERS);
        let want = sorted(vec![
            "start>classify",
            "classify>fix_bug",
            // the `case _:` goes through two helpers; the first returns early
            "classify>escalate",
            "classify>look_up",
            "look_up>draft_answer",
            "fix_bug>record",
            "escalate>record",
            "draft_answer>record",
            "record>end",
        ]);
        assert_eq!(picture(&i), want, "{:?}", i.warnings);
        assert!(!i.warnings.iter().any(|w| w.contains("never called")), "{:?}", i.warnings);
    }

    #[test]
    fn a_functional_picture_handles_guards_gathered_helpers_recursion_and_helpers_of_tasks() {
        let src = r#"
import asyncio
from langgraph.func import entrypoint, task

@task
def check(x):
    return x

@task
def left(x):
    return x

@task
def right(x):
    return x

@task
def deep(x):
    return again(x)

@task
def leaf(x):
    return x

def again(x):
    leaf(x)
    return again(x)

async def go_left(x):
    return await left(x)

async def go_right(x):
    return await right(x)

@entrypoint()
async def flow(x):
    match x:
        case 1 if await check(x): await deep(x)
    await asyncio.gather(go_left(x), go_right(x))
"#;
        let i = imp(src);
        let want = sorted(vec![
            "start>check",
            // no `case _:`, so the block may be passed over
            "start>left", "start>right", "check>left", "check>right",
            "check>deep", "deep>left", "deep>right",
            "deep>leaf",
            "left>end", "right>end",
        ]);
        assert_eq!(picture(&i), want, "{:?}", i.warnings);
    }

    #[test]
    fn a_functional_entrypoint_shows_branches_parallel_calls_and_tasks_calling_tasks() {
        let src = r#"
import asyncio
from langgraph.func import entrypoint, task


@task
def clean(x):
    return x


@task
def plan(x):
    return clean(x).result()


@task
def web(x):
    return x


@task
def docs(x):
    return x


@task
def short(x):
    return x


@task
def long(x):
    return x


@task
def join(a, b):
    return a + b


@entrypoint()
async def flow(x):
    p = await plan(x)
    if len(p) > 3:
        a = await long(p)
    else:
        a = await short(p)
    found, read = await asyncio.gather(web(a), docs(a))
    left = web(found)
    right = docs(read)
    return await join(left.result(), right.result())
"#;
        let i = imp(src);
        let name = |id: NodeId| i.graph.node(id).map(|n| match n.kind {
            Kind::Start => "start".to_string(),
            Kind::End => "end".to_string(),
            _ => n.ident.clone(),
        }).unwrap_or_default();
        let mut edges: Vec<String> = i.graph.edges.iter().map(|e| format!("{}>{}", name(e.from), name(e.to))).collect();
        edges.sort();
        let mut want = ["start>plan", "plan>clean", "plan>long", "plan>short", "long>web", "long>docs", "short>web", "short>docs", "docs>web", "web>docs", "web>join", "docs>join", "join>end"];
        want.sort_unstable();
        assert_eq!(edges, want, "{:?}", i.warnings);
        assert!(!i.warnings.iter().any(|w| w.contains("never called")), "{:?}", i.warnings);
    }

    #[test]
    fn a_compiled_graph_added_as_a_node_imports_as_a_subgraph() {
        let i = imp(SUBGRAPH);
        let kind = |id: &str| i.graph.nodes.iter().find(|n| n.ident == id).map(|n| n.kind);
        assert_eq!(kind("research_team"), Some(Kind::Subgraph), "a name assigned from .compile()");
        assert_eq!(kind("summarise"), Some(Kind::Subgraph), "a .compile() call in add_node");
        assert_ne!(kind("write_report"), Some(Kind::Subgraph));
        assert!(i.graph.issues().is_empty(), "an imported subgraph keeps its code: {:?}", i.graph.issues());
    }

    /// A method or an inner function higher up in the file once gave a node its kind and its run-time targets, and a router
    /// its rules, because the first `def` of that name was taken.
    #[test]
    fn a_node_gets_its_own_function_not_another_one_of_the_same_name() {
        let i = imp(SAME_NAME);
        let kind = |id: &str| i.graph.nodes.iter().find(|n| n.ident == id).map(|n| n.kind);
        for id in ["plan", "write", "check", "publish"] {
            assert_eq!(kind(id), Some(Kind::Tool), "{id}: the function calls no model, the other one of that name does");
        }
        assert!(i.graph.edges.iter().all(|e| e.kind != EdgeKind::Dynamic), "Planner.write's goto is not the node's");
        let router = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        assert!(router.rules.iter().any(|r| r.expr.as_deref().is_some_and(|e| e.contains("state.score"))), "{:?}", router.rules);
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    }

    /// The docstring of the function an expression means at the line that starts with `USE`.
    fn meant(src: &str, name: &str) -> Option<String> {
        let cx = Cx::new(src);
        let at = cx.lines.iter().position(|l| l.first_name() == Some("USE")).expect("a USE line");
        let toks = pysrc::lex(name);
        let e = parse_expr(name, &pysrc::logical_lines(name, &toks)[0].toks).unwrap();
        cx.find_def(&e, at).map(|d| d.docstring.clone().unwrap_or_default())
    }

    #[test]
    fn a_plain_name_is_looked_up_from_the_line_outwards() {
        let src = r#"
class A:
    def step(self):
        "method"

def step(state):
    "module"

def helper():
    def step(state):
        "inner of another function"

def build():
    def step(state):
        "inner"
    USE
"#;
        assert_eq!(meant(src, "step").as_deref(), Some("inner"));
        assert_eq!(meant(&src.replace("    USE", "USE"), "step").as_deref(), Some("module"));
        // a builder in a method does not see the class's own names
        let in_method = "def step(s):\n    \"module\"\nclass A:\n    def step(self):\n        \"method\"\n    def build(self):\n        USE\n";
        assert_eq!(meant(in_method, "step").as_deref(), Some("module"));
        // the last definition above the line counts; a function that is only a method elsewhere, or imported, is not known
        let twice = "def step(s):\n    \"one\"\ndef step(s):\n    \"two\"\nUSE\ndef step(s):\n    \"three\"\n";
        assert_eq!(meant(twice, "step").as_deref(), Some("two"));
        assert_eq!(meant("from nodes import step\nclass A:\n    def step(self):\n        \"method\"\nUSE\n", "step"), None);
    }

    #[test]
    fn a_method_is_looked_up_in_the_class_of_its_object() {
        let src = r#"
import nodes
from other import Remote

class Base:
    def shared(self):
        "base"

class A(Base):
    def step(self):
        "a"

class B(Base):
    def __init__(self):
        self.a = A()
        self.far = Remote()

    def step(self):
        "b"

    def build(self, given):
        USE

def step(state):
    "module"

a = A()
"#;
        for (name, text) in [
            ("self.step", Some("b")),
            ("self.shared", Some("base")),
            ("self.a.step", Some("a")),
            ("a.step", Some("a")),
            ("A().step", Some("a")),
            ("A.step", Some("a")),
            ("step", Some("module")),
            // not in this file, or not to be told apart: no function rather than a wrong one
            ("nodes.step", None),
            ("self.far.step", None),
            ("Remote().step", None),
            ("given.step", None),
            // the only method of that name
            ("given.shared", Some("base")),
            ("self.missing", None),
        ] {
            assert_eq!(meant(src, name).as_deref(), text, "{name}");
        }
        // a base class that wires a method only its subclasses have; a class that names itself as its base ends
        let base = "class G:\n    def build(self):\n        USE\nclass Other:\n    def step(self):\n        \"other\"\nclass H(G):\n    def step(self):\n        \"h\"\n";
        assert_eq!(meant(base, "self.step").as_deref(), Some("h"));
        assert_eq!(meant("class G(G):\n    def build(self):\n        USE\n    def x(self):\n        \"x\"\n", "self.x").as_deref(), Some("x"));
    }

    /// Two routers of the same name with the same destinations are one block only when they are the same function.
    #[test]
    fn routers_of_the_same_name_in_two_classes_stay_apart() {
        let src = "from langgraph.graph import StateGraph\nclass A:\n    def pick(self, state):\n        if state[\"x\"] == 1:\n            return \"c\"\n        return \"d\"\nclass B:\n    def pick(self, state):\n        if state[\"x\"] == 2:\n            return \"c\"\n        return \"d\"\ng = StateGraph(dict)\ng.add_node(\"a\", f)\ng.add_node(\"b\", f)\ng.add_conditional_edges(\"a\", A().pick, {\"c\": \"c\", \"d\": \"d\"})\ng.add_conditional_edges(\"b\", B().pick, {\"c\": \"c\", \"d\": \"d\"})\n";
        let count = |s: &str| imp(s).graph.nodes.iter().filter(|n| n.kind == Kind::Conditional).count();
        assert_eq!(count(src), 2);
        assert_eq!(count(&src.replace("B().pick", "A().pick")), 1);
    }

    #[test]
    fn untouched_graph_exports_identically() {
        for src in [REACT, FANOUT, TRIAGE, BRANCH_FAN_OUT, MAP_REDUCE, COMMAND_AUTHORING, SUBGRAPH, SAME_NAME] {
            let i = imp(src);
            let p = i.graph.provenance.as_deref().unwrap();
            assert_eq!(export::patch(&i.graph, p).unwrap(), src);
        }
    }

    /// Export of an unedited import is the file itself: also where the patch would rewrite wiring lines, where the
    /// builder cannot be edited, and for the Functional API, which has no builder.
    #[test]
    fn export_writes_an_unedited_import_as_a_copy() {
        let compile_options = include_str!("../fixtures/compile_options.py");
        for src in [REACT, CHAINED, COMMAND, FUNCTION, FANOUT, BRANCH_FAN_OUT, MAP_REDUCE, COMMAND_AUTHORING, SUBGRAPH, FUNCTIONAL, FUNCTIONAL_HELPERS, LITERAL, SEQUENCE, SAME_NAME, TRIAGE, compile_options] {
            let mut i = imp(src);
            // where a card stands does not reach the code
            i.graph.nodes[0].pos.x += 40.0;
            let out = export::export_plan(&i.graph, "Renamed", std::path::Path::new("."));
            assert_eq!(out.code, src, "{}", out.note);
        }
        // a custom workflow class is converted: that is what its import is for
        let converted = imp(include_str!("../fixtures/workflow_object.py"));
        let out = export::export_plan(&converted.graph, &converted.name, std::path::Path::new("."));
        assert!(out.code.contains("StateGraph("), "{}", out.code);
    }

    #[test]
    fn export_of_an_edited_import_is_not_a_copy() {
        for src in [CHAINED, FUNCTIONAL, SEQUENCE] {
            let mut i = imp(src);
            let (start, end) = (i.graph.nodes.iter().find(|n| n.kind == Kind::Start).unwrap().id, i.graph.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id);
            let added = i.graph.add_node(Kind::Tool, egui::pos2(0.0, 0.0));
            i.graph.node_mut(added).unwrap().ident = "added_step".into();
            assert!(i.graph.connect(start, 0, added, 0) && i.graph.connect(added, 0, end, 0));
            let out = export::export_plan(&i.graph, &i.name, std::path::Path::new("."));
            assert!(out.code != src && out.code.contains("added_step"), "{}", out.code);
        }
    }

    #[test]
    fn exported_files_import_back_to_the_same_graph() {
        for src in [REACT, CHAINED, COMMAND, FUNCTION, FANOUT, SEQUENCE, BRANCH_FAN_OUT, MAP_REDUCE, COMMAND_AUTHORING, SAME_NAME] {
            let a = imp(src);
            let plan = export::plan(&a.graph, &a.name, Path::new("."));
            let b = imp(&plan.code);
            // appended graphs are named differently but have the same shape
            assert_eq!(flat_edges(&a.graph), flat_edges(&b.graph), "{}", plan.code);
        }
    }

    #[test]
    fn editing_a_rule_rewrites_only_that_router() {
        let mut i = imp(FUNCTION);
        let id = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap().id;
        i.graph.node_mut(id).unwrap().rules[0].expr = Some("state.in_stock and state.express".into());
        let p = i.graph.provenance.as_deref().unwrap();
        let out = export::patch(&i.graph, p).unwrap();
        assert!(out.contains("if state[\"in_stock\"] and state[\"express\"]:"), "{out}");
        assert_eq!(out.matches("def stock_router(").count(), 1, "the old router is replaced");
        assert!(out.contains("def check_stock(state: OrderState) -> dict:"), "other functions are untouched");
        // the result must still be importable and equivalent
        assert_eq!(flat_edges(&imp(&out).graph), flat_edges(&i.graph));
    }

    const TWO_RULES: &str = r#"
from langgraph.graph import END, START, StateGraph

def a(state): return {}
def b(state): return {}

def route(s):
    if FIRST == "x":
        return "b"
    if SECOND > 2:
        return "a"
    return END

g = StateGraph(dict)
g.add_node("a", a)
g.add_node("b", b)
g.add_edge(START, "a")
g.add_edge("b", END)
g.add_conditional_edges("a", route, {"a": "a", "b": "b", END: END})
app = g.compile()
"#;

    /// Edits the first rule of a router whose other rule is `second` in the source; gives the new module.
    fn edit_first_rule(first: &str, second: &str) -> String {
        let mut i = imp(&TWO_RULES.replace("FIRST", first).replace("SECOND", second));
        let route = i.graph.nodes.iter_mut().find(|n| n.kind == Kind::Conditional).unwrap();
        let expr = route.rules[0].expr.as_mut().unwrap();
        *expr = expr.replace("\"x\"", "\"y\"");
        export::patch(&i.graph, i.graph.provenance.as_deref().unwrap()).unwrap()
    }

    #[test]
    fn editing_one_rule_keeps_how_the_others_read_the_state() {
        let out = edit_first_rule("s[\"p\"]", "s.get(\"n\", 0)");
        assert!(out.contains("if state[\"p\"] == \"y\":") && out.contains("if state.get(\"n\", 0) > 2:"), "{out}");
        let out = edit_first_rule("s.get('p')", "len(s[\"list\"])");
        assert!(out.contains("if state.get('p') == \"y\":") && out.contains("if len(state[\"list\"]) > 2:"), "{out}");
        // the state is an object with attributes
        let out = edit_first_rule("s.p", "s.n");
        assert!(out.contains("if state.p == \"y\":") && out.contains("if state.n > 2:"), "{out}");
    }

    #[test]
    fn opaque_router_is_kept_and_a_new_one_added_when_edited() {
        let mut i = imp(REACT);
        let id = i.graph.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap().id;
        i.graph.node_mut(id).unwrap().rules[0].expr = Some("state.n > 3".into());
        let p = i.graph.provenance.as_deref().unwrap();
        let out = export::patch(&i.graph, p).unwrap();
        assert!(out.contains("def tools_condition_graphelier(") || out.contains("_graphelier("), "{out}");
    }

    #[test]
    fn new_nodes_get_stubs_and_wiring() {
        let mut i = imp(CHAINED);
        let n = i.graph.add_node(Kind::Agent, egui::pos2(0.0, 0.0));
        let ident = i.graph.node(n).unwrap().ident.clone();
        let publish = i.graph.nodes.iter().find(|x| x.ident == "publish").unwrap().id;
        assert!(i.graph.connect(publish, 0, n, 0));
        let p = i.graph.provenance.as_deref().unwrap();
        let out = export::patch(&i.graph, p).unwrap();
        assert!(out.contains(&format!("def {ident}(state: S) -> dict:")), "{out}");
        assert!(out.contains(&format!("workflow.add_node(\"{ident}\", {ident})")), "{out}");
        assert!(out.contains(&format!("workflow.add_edge(\"publish\", \"{ident}\")")), "{out}");
        // stubs come before the builder so the names exist when add_node runs
        assert!(out.find(&format!("def {ident}(")).unwrap() < out.find("workflow = StateGraph").unwrap());
    }

    #[test]
    fn unsupported_input_degrades_instead_of_failing() {
        assert!(import_python("", None).is_err());
        assert!(import_python("print('hello')\n", None).is_err());
        assert!(import_python("def f(:\n  ((((\n", None).is_err());
    }

    /// Loops over literal lists are written out, and `compile()`'s breakpoints and checkpointer become settings.
    #[test]
    fn compile_options_and_literal_loops_are_read() {
        let src = include_str!("../fixtures/compile_options.py");
        let imported = import_python(src, None).unwrap();
        let g = &imported.graph;
        let node = |name: &str| g.nodes.iter().find(|n| n.ident == name).unwrap_or_else(|| panic!("no node {name}: {:?}", imported.warnings));
        assert_eq!(g.nodes.len(), 5, "{:?}", imported.warnings);
        assert_eq!(g.edges.len(), 4, "{:?}", imported.warnings);
        assert!(node("shout").cfg.pause_before && !node("shout").cfg.pause_after && !node("clean").cfg.pause_before);
        assert!(g.settings.checkpointer);
        assert_eq!(imported.warnings, vec!["compile(name=…) stays in the source and isn't shown; Run in Graphelier doesn't use it".to_string()]);

        // the loop keeps the builder from being patched, so Export appends and the source stays as it was
        let dir = crate::safefs::test_dir();
        assert!(crate::export::plan(g, "Shout", &dir).code.starts_with(src));
        // a changed breakpoint is written to the appended graph's compile()
        let mut changed = import_python(src, None).unwrap().graph;
        let sign = node("sign").id;
        changed.node_mut(sign).unwrap().cfg.pause_after = true;
        let code = crate::export::plan(&changed, "Shout", &dir).code;
        assert!(code.contains("interrupt_before=[\"shout\"], interrupt_after=[\"sign\"]"), "{code}");

        // without loops the builder is patched: untouched is byte identical, changed breakpoints are not dropped
        let plain = "from typing import TypedDict\nfrom langgraph.graph import END, START, StateGraph\n\n\nclass State(TypedDict):\n    x: int\n\n\ndef a(state):\n    return {}\n\n\nbuilder = StateGraph(State)\nbuilder.add_node(\"a\", a)\nbuilder.add_edge(START, \"a\")\nbuilder.add_edge(\"a\", END)\ngraph = builder.compile(interrupt_after=[\"a\"])\n";
        let g = import_python(plain, None).unwrap().graph;
        let p = g.provenance.as_deref().unwrap();
        assert_eq!(crate::export::patch(&g, p).unwrap(), plain);
        let mut changed = import_python(plain, None).unwrap().graph;
        let id = changed.nodes.iter().find(|n| n.ident == "a").unwrap().id;
        changed.node_mut(id).unwrap().cfg.pause_after = false;
        assert!(crate::export::patch(&changed, p).is_err(), "the source's compile() still pauses");
    }
}
