//! A small, dependency-free Python front end: just enough lexing and expression
//! parsing to read LangGraph builder code.
//!
//! * [`lex`] turns source text into tokens (strings, names, numbers, operators),
//!   tracking byte offsets so callers can slice the original text.
//! * [`logical_lines`] groups tokens into logical lines (a statement, however many
//!   physical lines it spans) with their indentation and byte span.
//! * [`parse_expr`] parses an expression into a tiny [`Expr`] tree. Anything it
//!   does not understand degrades to [`Expr::Other`] holding the raw source text
//!   instead of failing, so unusual code never aborts an import.
//!
//! Nothing in here executes or evaluates Python.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Name(String),
    /// A plain (non-f) string literal, already unescaped. Adjacent literals are
    /// concatenated by the expression parser.
    Str(String),
    /// f-strings and bytes literals: kept as raw text, never interpreted.
    RawStr(String),
    Num(String),
    Op(&'static str),
    Newline,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Range<usize>,
}

const OPS3: [&str; 5] = ["**=", "//=", ">>=", "<<=", "..."];
const OPS2: [&str; 21] = [
    "->", ":=", "==", "!=", "<=", ">=", "**", "//", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=",
    "|=", "^=", "@=", "<>", "~=",
];
const OPS1: &str = "()[]{},:.;=+-*/%@<>!~^&|?$`";

fn static_op(s: &str) -> &'static str {
    for o in OPS3.iter().chain(OPS2.iter()) {
        if *o == s {
            return o;
        }
    }
    for (i, c) in OPS1.char_indices() {
        if s.len() == c.len_utf8() && s.starts_with(c) {
            return &OPS1[i..i + c.len_utf8()];
        }
    }
    "?"
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Tokenise Python source. Never fails: malformed input yields best-effort tokens.
pub fn lex(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out: Vec<Token> = vec![];
    let mut i = 0usize;
    let mut depth: i32 = 0;
    let n = b.len();

    while i < n {
        let c = src[i..].chars().next().unwrap();
        match c {
            ' ' | '\t' | '\r' | '\x0c' => i += 1,
            '\n' => {
                if depth <= 0 {
                    out.push(Token {
                        tok: Tok::Newline,
                        span: i..i + 1,
                    });
                    depth = 0;
                }
                i += 1;
            }
            '\\' if src[i + 1..].starts_with('\n') => i += 2,
            '\\' if src[i + 1..].starts_with("\r\n") => i += 3,
            '#' => {
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
            }
            '"' | '\'' => {
                let (tok, end) = lex_string(src, i, i, "");
                out.push(Token { tok, span: i..end });
                i = end;
            }
            c if c.is_ascii_digit() || (c == '.' && src[i + 1..].starts_with(|d: char| d.is_ascii_digit())) => {
                let s = i;
                i += 1;
                while i < n {
                    let ch = b[i] as char;
                    let prev = b[i - 1] as char;
                    if ch.is_ascii_alphanumeric()
                        || ch == '_'
                        || ch == '.'
                        || ((ch == '+' || ch == '-') && (prev == 'e' || prev == 'E'))
                    {
                        i += 1;
                    } else {
                        break;
                    }
                }
                out.push(Token {
                    tok: Tok::Num(src[s..i].to_string()),
                    span: s..i,
                });
            }
            c if is_ident_start(c) => {
                let s = i;
                while i < n {
                    let ch = src[i..].chars().next().unwrap();
                    if is_ident_char(ch) {
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let word = &src[s..i];
                // String prefix?
                let lower = word.to_ascii_lowercase();
                let is_prefix = word.len() <= 2
                    && !lower.is_empty()
                    && lower.chars().all(|c| matches!(c, 'r' | 'u' | 'b' | 'f'))
                    && i < n
                    && (b[i] == b'"' || b[i] == b'\'');
                if is_prefix {
                    let (tok, end) = lex_string(src, s, i, &lower);
                    out.push(Token { tok, span: s..end });
                    i = end;
                } else {
                    out.push(Token {
                        tok: Tok::Name(word.to_string()),
                        span: s..i,
                    });
                }
            }
            _ => {
                let s = i;
                let rest = &src[i..];
                let mut matched: Option<&str> = None;
                for len in [3usize, 2] {
                    if rest.len() >= len && rest.is_char_boundary(len) {
                        let cand = &rest[..len];
                        if OPS3.contains(&cand) || OPS2.contains(&cand) {
                            matched = Some(cand);
                            break;
                        }
                    }
                }
                let text = matched.unwrap_or(&rest[..c.len_utf8()]);
                i += text.len();
                match text {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth = (depth - 1).max(0),
                    _ => {}
                }
                out.push(Token {
                    tok: Tok::Op(static_op(text)),
                    span: s..i,
                });
            }
        }
    }
    out.push(Token {
        tok: Tok::Newline,
        span: n..n,
    });
    out
}

/// Lex a string starting at `quote_at`. `start` is where the literal (incl. prefix) begins.
fn lex_string(src: &str, start: usize, quote_at: usize, prefix: &str) -> (Tok, usize) {
    let b = src.as_bytes();
    let n = b.len();
    let q = b[quote_at];
    let triple = quote_at + 2 < n && b[quote_at + 1] == q && b[quote_at + 2] == q;
    let raw = prefix.contains('r');
    let body_start = quote_at + if triple { 3 } else { 1 };
    let mut i = body_start;
    let mut body_end = n;
    let mut end = n;
    while i < n {
        if b[i] == b'\\' {
            // an escaped line break may be two characters
            i += if b[i..].starts_with(b"\\\r\n") { 3 } else { 2 };
            continue;
        }
        if triple {
            if b[i] == q && i + 2 < n && b[i + 1] == q && b[i + 2] == q {
                body_end = i;
                end = i + 3;
                break;
            }
        } else {
            if b[i] == q {
                body_end = i;
                end = i + 1;
                break;
            }
            if b[i] == b'\n' {
                // Unterminated single-line string: stop at the newline.
                body_end = i;
                end = i;
                break;
            }
        }
        i += 1;
    }
    let body_end = body_end.min(n);
    let end = end.min(n);
    let body = src.get(body_start..body_end).unwrap_or("");
    let text = src.get(start..end).unwrap_or("").to_string();
    if prefix.contains('f') || prefix.contains('b') {
        return (Tok::RawStr(text), end);
    }
    let value = if raw { Some(body.to_string()) } else { unescape(body) };
    (value.map_or(Tok::RawStr(text), Tok::Str), end)
}

/// The value of a string literal's text. `None` when only Python can tell it: a character given by name, or half a
/// surrogate pair.
fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some('\'') => out.push('\''),
            Some('"') => out.push('"'),
            Some('\n') => {}
            Some('\r') if it.peek() == Some(&'\n') => {
                it.next();
            }
            Some('a') => out.push('\u{7}'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            Some(first @ '0'..='7') => {
                let mut code = first.to_digit(8)?;
                for _ in 0..2 {
                    let Some(digit) = it.peek().and_then(|c| c.to_digit(8)) else { break };
                    code = code * 8 + digit;
                    it.next();
                }
                out.push(char::from_u32(code)?);
            }
            Some(kind @ ('x' | 'u' | 'U')) => {
                let digits = match kind {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut code = 0u32;
                for _ in 0..digits {
                    code = code.checked_mul(16)? + it.next()?.to_digit(16)?;
                }
                out.push(char::from_u32(code)?);
            }
            Some('N') => return None,
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Logical lines
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Line {
    /// Indentation in columns (tab = next multiple of 8).
    pub indent: usize,
    /// Tokens of the statement (no Newline token).
    pub toks: Vec<Token>,
    /// Byte range from the start of the first physical line through its trailing newline.
    pub span: Range<usize>,
}

impl Line {
    pub fn first_name(&self) -> Option<&str> {
        match self.toks.first().map(|t| &t.tok) {
            Some(Tok::Name(n)) => Some(n),
            _ => None,
        }
    }
}

pub fn logical_lines(src: &str, toks: &[Token]) -> Vec<Line> {
    let mut lines = vec![];
    let mut cur: Vec<Token> = vec![];
    for t in toks {
        if t.tok == Tok::Newline {
            if cur.is_empty() {
                continue;
            }
            let first = cur[0].span.start;
            let line_start = src[..first].rfind('\n').map_or(0, |p| p + 1);
            let mut indent = 0usize;
            for ch in src[line_start..first].chars() {
                match ch {
                    '\t' => indent = (indent / 8 + 1) * 8,
                    _ => indent += 1,
                }
            }
            let last = cur.last().unwrap().span.end;
            let line_end = src[last..].find('\n').map_or(src.len(), |p| last + p + 1);
            lines.push(Line {
                indent,
                toks: std::mem::take(&mut cur),
                span: line_start..line_end,
            });
        } else {
            cur.push(t.clone());
        }
    }
    lines
}

// ---------------------------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Str(String),
    Name(String),
    Num(String),
    Attr(Box<Expr>, String),
    Call {
        func: Box<Expr>,
        args: Vec<Expr>,
        kwargs: Vec<(String, Expr)>,
        /// Byte span of the text between the parentheses.
        args_span: Range<usize>,
    },
    Subscript(Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    /// Operators, ternaries, comparisons etc. The operands we understood.
    Bin(Vec<Expr>),
    /// Anything we chose not to interpret, as raw source text.
    Other(String),
}

impl Expr {
    /// `a`, `a.b`, `a.b.c` as a dotted string.
    pub fn dotted(&self) -> Option<String> {
        match self {
            Expr::Name(n) => Some(n.clone()),
            Expr::Attr(base, a) => base.dotted().map(|b| format!("{b}.{a}")),
            _ => None,
        }
    }

    /// Last identifier of a name or dotted path.
    pub fn last_name(&self) -> Option<&str> {
        match self {
            Expr::Name(n) => Some(n),
            Expr::Attr(_, a) => Some(a),
            _ => None,
        }
    }

    /// All string literals found anywhere in `Literal[...]` subscripts within this expression.
    pub fn literal_strings(&self, out: &mut Vec<String>) {
        match self {
            Expr::Subscript(base, idx) => {
                if base.last_name() == Some("Literal") {
                    collect_strs(idx, out);
                } else {
                    base.literal_strings(out);
                    idx.literal_strings(out);
                }
            }
            Expr::Bin(parts) | Expr::List(parts) | Expr::Tuple(parts) => {
                for p in parts {
                    p.literal_strings(out);
                }
            }
            _ => {}
        }
    }
}

fn collect_strs(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Str(s) => out.push(s.clone()),
        Expr::Tuple(items) | Expr::List(items) => items.iter().for_each(|i| collect_strs(i, out)),
        _ => {}
    }
}

const KEYWORD_OPS: [&str; 10] = ["and", "or", "not", "in", "is", "if", "else", "await", "for", "async"];

/// The longest chain of `.name`, `(..)` and `[..]` read after one value; one inside n brackets gets an nth of it. The tree
/// is as deep as the chain is long, and walking or dropping one of tens of thousands would overflow the stack.
const MAX_CHAIN: usize = 2000;

pub struct Parser<'a> {
    src: &'a str,
    toks: &'a [Token],
    pos: usize,
    depth: usize,
}

/// Parse the whole token slice as one expression. Returns `None` for an empty slice.
pub fn parse_expr(src: &str, toks: &[Token]) -> Option<Expr> {
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser {
        src,
        toks,
        pos: 0,
        depth: 0,
    };
    let first = p.expr();
    // A bare comma list is a tuple.
    if p.peek_op(",") {
        let mut items = vec![first];
        while p.eat_op(",") {
            if p.at_end() {
                break;
            }
            items.push(p.expr());
        }
        return Some(Expr::Tuple(items));
    }
    if !p.at_end() {
        // Trailing tokens we did not consume: keep everything as raw text.
        return Some(Expr::Other(raw(src, toks)));
    }
    Some(first)
}

fn raw(src: &str, toks: &[Token]) -> String {
    raw_text(src, toks)
}

/// The exact source text covered by `toks` (including anything between them).
pub fn raw_text(src: &str, toks: &[Token]) -> String {
    match (toks.first(), toks.last()) {
        (Some(a), Some(b)) => src.get(a.span.start..b.span.end).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

impl<'a> Parser<'a> {
    fn at_end(&self) -> bool {
        self.pos >= self.toks.len()
    }
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if *o == op)
    }
    fn eat_op(&mut self, op: &str) -> bool {
        if self.peek_op(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn peek_name(&self, name: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(n)) if n == name)
    }

    fn is_closer(&self) -> bool {
        matches!(self.peek(), Some(Tok::Op(")" | "]" | "}" | "," | ":" | "=" | ";")))
    }

    /// Skip tokens until a delimiter at bracket depth 0, returning the raw text skipped.
    fn skip_to_delim(&mut self) -> String {
        let start = self.pos;
        let mut depth = 0i32;
        while let Some(t) = self.toks.get(self.pos) {
            match &t.tok {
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
            self.pos += 1;
        }
        raw(self.src, &self.toks[start..self.pos])
    }

    fn expr(&mut self) -> Expr {
        self.depth += 1;
        if self.depth > 64 {
            self.depth -= 1;
            let r = self.skip_to_delim();
            return Expr::Other(r);
        }
        let e = self.expr_inner();
        self.depth -= 1;
        e
    }

    fn expr_inner(&mut self) -> Expr {
        if self.peek_name("lambda") {
            return Expr::Other(self.skip_to_delim());
        }
        let first = self.operand();
        let mut parts = vec![first];
        loop {
            match self.peek() {
                Some(Tok::Op(o))
                    if matches!(
                        *o,
                        "+" | "-" | "*" | "/" | "%" | "@" | "|" | "&" | "^" | "<" | ">" | "==" | "!=" | "<=" | ">=" | "**" | "//" | "<<" | ">>" | ":="
                    ) =>
                {
                    self.pos += 1;
                    parts.push(self.operand());
                }
                Some(Tok::Name(n)) if KEYWORD_OPS.contains(&n.as_str()) && n != "for" && n != "async" => {
                    self.pos += 1;
                    if self.at_end() || self.is_closer() {
                        break;
                    }
                    parts.push(self.operand());
                }
                _ => break,
            }
        }
        if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            Expr::Bin(parts)
        }
    }

    /// A primary with optional prefix operators and trailers.
    fn operand(&mut self) -> Expr {
        while matches!(self.peek(), Some(Tok::Op("-" | "+" | "~" | "*" | "**")))
            || self.peek_name("not")
            || self.peek_name("await")
        {
            self.pos += 1;
        }
        let start = self.pos;
        let mut e = self.atom();
        let mut links = 0;
        loop {
            links += 1;
            if links > MAX_CHAIN / self.depth.max(1) {
                // the rest is still read, but not kept: what the chain says is given as text
                e = Expr::Other(String::new());
            }
            if self.eat_op(".") {
                match self.peek().cloned() {
                    Some(Tok::Name(n)) => {
                        self.pos += 1;
                        e = Expr::Attr(Box::new(e), n);
                    }
                    _ => break,
                }
            } else if self.peek_op("(") {
                e = self.call(e);
            } else if self.peek_op("[") {
                self.pos += 1;
                let idx = self.subscript_body();
                self.eat_op("]");
                e = Expr::Subscript(Box::new(e), Box::new(idx));
            } else {
                break;
            }
        }
        if links > MAX_CHAIN / self.depth.max(1) {
            return Expr::Other(raw(self.src, &self.toks[start..self.pos]));
        }
        e
    }

    fn subscript_body(&mut self) -> Expr {
        if self.peek_op("]") {
            return Expr::Tuple(vec![]);
        }
        let first = self.slice_item();
        if self.peek_op(",") {
            let mut items = vec![first];
            while self.eat_op(",") {
                if self.peek_op("]") {
                    break;
                }
                items.push(self.slice_item());
            }
            return Expr::Tuple(items);
        }
        first
    }

    fn slice_item(&mut self) -> Expr {
        let e = if self.peek_op(":") {
            Expr::Other(String::new())
        } else {
            self.expr()
        };
        if self.eat_op(":") {
            // slice: consume the rest of this item
            while !self.at_end() && !matches!(self.peek(), Some(Tok::Op("]" | ","))) {
                self.pos += 1;
            }
            return Expr::Other(String::new());
        }
        e
    }

    fn call(&mut self, func: Expr) -> Expr {
        let open = self.pos;
        self.pos += 1; // (
        let mut args = vec![];
        let mut kwargs = vec![];
        loop {
            if self.at_end() || self.peek_op(")") {
                break;
            }
            // keyword argument?
            if let (Some(Tok::Name(n)), Some(Tok::Op("="))) = (
                self.toks.get(self.pos).map(|t| &t.tok),
                self.toks.get(self.pos + 1).map(|t| &t.tok),
            ) {
                let name = n.clone();
                self.pos += 2;
                let v = self.expr();
                kwargs.push((name, v));
            } else {
                let before = self.pos;
                let e = self.expr();
                // generator expression argument: f(x for x in y)
                if self.peek_name("for") {
                    let r = self.skip_to_delim();
                    args.push(Expr::Other(r));
                } else {
                    args.push(e);
                }
                if self.pos == before {
                    self.pos += 1; // guarantee progress
                }
            }
            if !self.eat_op(",") {
                break;
            }
        }
        let close = self.pos;
        self.eat_op(")");
        let args_span = match (self.toks.get(open), self.toks.get(close)) {
            (Some(o), Some(c)) if close > open => o.span.end..c.span.start.max(o.span.end),
            (Some(o), _) => o.span.end..o.span.end,
            _ => 0..0,
        };
        Expr::Call {
            func: Box::new(func),
            args,
            kwargs,
            args_span,
        }
    }

    fn atom(&mut self) -> Expr {
        let Some(t) = self.toks.get(self.pos).cloned() else {
            return Expr::Other(String::new());
        };
        match t.tok {
            Tok::Str(mut s) => {
                self.pos += 1;
                // implicit concatenation
                loop {
                    match self.peek() {
                        Some(Tok::Str(more)) => {
                            s.push_str(more);
                            self.pos += 1;
                        }
                        Some(Tok::RawStr(_)) => {
                            // "a" f"b": give up on a precise value
                            let r = self.skip_adjacent_strings(t.span.start);
                            return Expr::Other(r);
                        }
                        _ => break,
                    }
                }
                Expr::Str(s)
            }
            Tok::RawStr(r) => {
                self.pos += 1;
                while matches!(self.peek(), Some(Tok::Str(_) | Tok::RawStr(_))) {
                    self.pos += 1;
                }
                Expr::Other(r)
            }
            Tok::Num(n) => {
                self.pos += 1;
                Expr::Num(n)
            }
            Tok::Name(n) => {
                self.pos += 1;
                Expr::Name(n)
            }
            Tok::Op("(") => {
                self.pos += 1;
                if self.eat_op(")") {
                    return Expr::Tuple(vec![]);
                }
                let first = self.expr();
                if self.peek_name("for") {
                    let r = self.skip_to_delim();
                    self.eat_op(")");
                    return Expr::Other(r);
                }
                if self.peek_op(",") {
                    let mut items = vec![first];
                    while self.eat_op(",") {
                        if self.peek_op(")") {
                            break;
                        }
                        items.push(self.expr());
                    }
                    self.eat_op(")");
                    return Expr::Tuple(items);
                }
                self.eat_op(")");
                first
            }
            Tok::Op("[") => {
                self.pos += 1;
                let mut items = vec![];
                while !self.at_end() && !self.peek_op("]") {
                    let before = self.pos;
                    items.push(self.expr());
                    if self.peek_name("for") {
                        let r = self.skip_to_delim();
                        self.eat_op("]");
                        return Expr::Other(r);
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                    if self.pos == before {
                        self.pos += 1;
                    }
                }
                self.eat_op("]");
                Expr::List(items)
            }
            Tok::Op("{") => {
                self.pos += 1;
                let mut pairs = vec![];
                let mut set_items = vec![];
                while !self.at_end() && !self.peek_op("}") {
                    let before = self.pos;
                    if self.peek_op("**") {
                        self.pos += 1;
                        let _ = self.expr();
                    } else {
                        let k = self.expr();
                        if self.eat_op(":") {
                            let v = self.expr();
                            pairs.push((k, v));
                        } else {
                            set_items.push(k);
                        }
                        if self.peek_name("for") {
                            let r = self.skip_to_delim();
                            self.eat_op("}");
                            return Expr::Other(r);
                        }
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                    if self.pos == before {
                        self.pos += 1;
                    }
                }
                self.eat_op("}");
                if pairs.is_empty() && !set_items.is_empty() {
                    Expr::List(set_items)
                } else {
                    Expr::Dict(pairs)
                }
            }
            Tok::Op("...") => {
                self.pos += 1;
                Expr::Other("...".into())
            }
            _ => {
                // Unknown token: consume it so callers always make progress.
                self.pos += 1;
                Expr::Other(self.src.get(t.span.clone()).unwrap_or("").to_string())
            }
        }
    }

    fn skip_adjacent_strings(&mut self, start: usize) -> String {
        let mut end = start;
        while let Some(t) = self.toks.get(self.pos) {
            if matches!(t.tok, Tok::Str(_) | Tok::RawStr(_)) {
                end = t.span.end;
                self.pos += 1;
            } else {
                break;
            }
        }
        self.src.get(start..end).unwrap_or("").to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers shared by the importer
// ---------------------------------------------------------------------------------------------

/// Index of the first top-level (bracket depth 0) occurrence of `op` in `toks`.
pub fn find_top_op(toks: &[Token], op: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => depth -= 1,
            Tok::Op(o) if depth == 0 && *o == op => return Some(i),
            _ => {}
        }
    }
    None
}

/// Index of the matching close bracket for the opener at `open`.
pub fn matching_close(toks: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match &t.tok {
            Tok::Op("(" | "[" | "{") => depth += 1,
            Tok::Op(")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expr(s: &str) -> Expr {
        let toks = lex(s);
        let body: Vec<Token> = toks.into_iter().filter(|t| t.tok != Tok::Newline).collect();
        parse_expr(s, &body).unwrap()
    }

    #[test]
    fn strings_and_prefixes() {
        assert_eq!(expr(r#""a\"b""#), Expr::Str("a\"b".into()));
        assert_eq!(expr("'x' 'y'"), Expr::Str("xy".into()));
        assert_eq!(expr(r#"r"\d""#), Expr::Str("\\d".into()));
        assert!(matches!(expr(r#"f"{x}""#), Expr::Other(_)));
        assert_eq!(expr("\"\"\"hi\nthere\"\"\""), Expr::Str("hi\nthere".into()));
    }

    #[test]
    fn calls_and_kwargs() {
        let e = expr(r#"g.add_node("a", fn, retry=Policy(1, 2))"#);
        let Expr::Call { func, args, kwargs, .. } = e else { panic!() };
        assert_eq!(func.dotted().unwrap(), "g.add_node");
        assert_eq!(args.len(), 2);
        assert_eq!(kwargs[0].0, "retry");
    }

    #[test]
    fn dict_list_tuple() {
        let Expr::Dict(d) = expr(r#"{"a": "b", "c": END,}"#) else { panic!() };
        assert_eq!(d.len(), 2);
        let Expr::List(l) = expr(r#"["a", "b"]"#) else { panic!() };
        assert_eq!(l.len(), 2);
        let Expr::Tuple(t) = expr("1, 2") else { panic!() };
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn literal_annotation() {
        let e = expr(r#"Command[Literal["a", "b"]] | None"#);
        let mut out = vec![];
        e.literal_strings(&mut out);
        assert_eq!(out, vec!["a", "b"]);
        let mut out = vec![];
        expr(r#"Literal["only"]"#).literal_strings(&mut out);
        assert_eq!(out, vec!["only"]);
    }

    #[test]
    fn multiline_statement_is_one_logical_line() {
        let src = "x = foo(\n    1,\n    2,  # c\n)\ny = 2\n";
        let toks = lex(src);
        let lines = logical_lines(src, &toks);
        assert_eq!(lines.len(), 2);
        assert_eq!(&src[lines[0].span.clone()], "x = foo(\n    1,\n    2,  # c\n)\n");
    }

    #[test]
    fn lambdas_and_comprehensions_degrade_gracefully() {
        assert!(matches!(expr("lambda s: s['x']"), Expr::Other(_)));
        assert!(matches!(expr("[x for x in y]"), Expr::Other(_)));
        let Expr::Call { args, .. } = expr("f(lambda s: 1, 2)") else { panic!() };
        assert_eq!(args.len(), 2);
    }

    #[test]
    fn garbage_never_panics() {
        for s in [
            "", "(", ")))", "\"unterminated", "'''x", "f(", "{[}]", "a.b.", "x = = =", "\\", "def (:", "@@@", "((((((((((((((((((",
            "a if b else", "[1, 2", "g.add_edge(START,", "é = 'ü'", "0x1F.real", "x[::2]", "a[1:2, ::3]",
        ] {
            let toks = lex(s);
            let _ = logical_lines(s, &toks);
            let body: Vec<Token> = toks.into_iter().filter(|t| t.tok != Tok::Newline).collect();
            let _ = parse_expr(s, &body);
        }
    }

    #[test]
    fn long_chains_are_bounded() {
        for link in [".b", "(1)", "[0]", ".add_node('n', f)"] {
            assert!(matches!(expr(&format!("a{}", link.repeat(500))), Expr::Attr(..) | Expr::Call { .. } | Expr::Subscript(..)), "{link}");
            assert!(matches!(expr(&format!("a{}", link.repeat(50_000))), Expr::Other(_)), "{link}");
        }
        // chains within chains
        let mut nested = "a".to_string();
        for _ in 0..60 {
            nested = format!("a({nested}){}", ".b".repeat(3000));
        }
        let _ = expr(&nested);
    }

    #[test]
    fn escapes_in_strings_are_read_like_python() {
        let value = |s: &str| match expr(s) {
            Expr::Str(v) => Some(v),
            _ => None,
        };
        assert_eq!(value(r#""caf\u00e9 \xe9 \U0001F600 \101\0 \a\b\f\v \d \8""#).as_deref(), Some("café é 😀 A\0 \u{7}\u{8}\u{c}\u{b} \\d \\8"));
        assert_eq!(value("'one \\\r\ntwo'").as_deref(), Some("one two"));
        assert_eq!(value(r#"r"\u00e9""#).as_deref(), Some(r"\u00e9"));
        // only Python knows these, or they are not valid: kept as text, never a wrong value
        for s in [r#""\N{BULLET}""#, r#""\ud83d""#, r#""\x4""#, r#""\u12""#, r#""\UFFFFFFFF""#] {
            assert_eq!(value(s), None, "{s}");
        }
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let s = format!("{}1{}", "(".repeat(2000), ")".repeat(2000));
        let toks = lex(&s);
        let body: Vec<Token> = toks.into_iter().filter(|t| t.tok != Tok::Newline).collect();
        let _ = parse_expr(&s, &body);
    }
}
