//! A tiny dependency-free JSON reader/writer. Used for project files (`*.graphelier.json`) and for the
//! event lines the Python runner prints. It never panics on bad input (depth is capped).

use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    /// Insertion-ordered object.
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn arr(&self) -> &[Value] {
        match self {
            Value::Arr(a) => a,
            _ => &[],
        }
    }
    /// `obj.key` as a string, or `""`.
    pub fn s(&self, key: &str) -> String {
        self.get(key).and_then(Value::str).unwrap_or("").to_string()
    }
    pub fn f(&self, key: &str, default: f64) -> f64 {
        self.get(key).and_then(Value::num).unwrap_or(default)
    }
    pub fn b(&self, key: &str) -> bool {
        self.get(key).and_then(Value::bool).unwrap_or(false)
    }
}

pub fn obj(items: Vec<(&str, Value)>) -> Value {
    Value::Obj(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

pub fn string(s: &str) -> Value {
    Value::Str(s.to_string())
}

pub fn num(n: impl Into<f64>) -> Value {
    Value::Num(n.into())
}

fn escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(v: &Value, out: &mut String, indent: usize, pretty: bool) {
    let nl = |out: &mut String, level: usize| {
        if pretty {
            out.push('\n');
            for _ in 0..level {
                out.push_str("  ");
            }
        }
    };
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                let _ = write!(out, "{}", *n as i64);
            } else if n.is_finite() {
                let _ = write!(out, "{n}");
            } else {
                out.push_str("null");
            }
        }
        Value::Str(s) => escape(s, out),
        Value::Arr(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                nl(out, indent + 1);
                write_value(x, out, indent + 1, pretty);
            }
            nl(out, indent);
            out.push(']');
        }
        Value::Obj(kv) => {
            if kv.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (k, x)) in kv.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                nl(out, indent + 1);
                escape(k, out);
                out.push(':');
                if pretty {
                    out.push(' ');
                }
                write_value(x, out, indent + 1, pretty);
            }
            nl(out, indent);
            out.push('}');
        }
    }
}

pub fn to_string_pretty(v: &Value) -> String {
    let mut s = String::new();
    write_value(v, &mut s, 0, true);
    s.push('\n');
    s
}

/// JSON laid out for a person: objects keep their braces and quoted keys, but a long or multi-line string is
/// written under its key as plain indented text (real line breaks, no `\n` escapes), so an agent's report
/// reads as a report. Not valid JSON; use `to_string_pretty` to copy or parse.
pub fn to_string_readable(v: &Value) -> String {
    let mut s = String::new();
    readable(v, &mut s, 0);
    s.push('\n');
    s
}

fn is_prose(s: &str) -> bool {
    s.contains('\n') || s.chars().count() > 90
}

fn readable(v: &Value, out: &mut String, indent: usize) {
    let pad = |out: &mut String, n: usize| out.push_str(&"  ".repeat(n));
    match v {
        Value::Obj(kv) if !kv.is_empty() => {
            out.push('{');
            let mut after_prose = false;
            for (i, (k, x)) in kv.iter().enumerate() {
                if i > 0 && !after_prose {
                    out.push(',');
                }
                out.push('\n');
                if after_prose {
                    out.push('\n');
                }
                pad(out, indent + 1);
                escape(k, out);
                out.push(':');
                after_prose = false;
                match x {
                    Value::Str(s) if is_prose(s) => {
                        for line in s.trim_end().lines() {
                            out.push('\n');
                            if !line.trim().is_empty() {
                                pad(out, indent + 2);
                                out.push_str(line);
                            }
                        }
                        after_prose = true;
                    }
                    Value::Obj(inner) if !inner.is_empty() => {
                        out.push(' ');
                        readable(x, out, indent + 1);
                    }
                    _ => {
                        out.push(' ');
                        write_value(x, out, indent + 1, true);
                    }
                }
            }
            out.push('\n');
            pad(out, indent);
            out.push('}');
        }
        Value::Str(s) if is_prose(s) => out.push_str(s.trim_end()),
        _ => write_value(v, out, indent, true),
    }
}

pub fn to_string(v: &Value) -> String {
    let mut s = String::new();
    write_value(v, &mut s, 0, false);
    s
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

const MAX_DEPTH: usize = 64;

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }

    fn err<T>(&self, msg: &str) -> Result<T, String> {
        Err(format!("{msg} at byte {}", self.i))
    }

    fn lit(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            self.err("invalid literal")
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return self.err("short \\u escape");
        }
        let s = std::str::from_utf8(&self.b[self.i..self.i + 4]).map_err(|_| "bad \\u escape".to_string())?;
        let n = u32::from_str_radix(s, 16).map_err(|_| "bad \\u escape".to_string())?;
        self.i += 4;
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // opening quote
        let mut out: Vec<u8> = vec![];
        loop {
            let Some(&c) = self.b.get(self.i) else { return self.err("unterminated string") };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return self.err("bad escape") };
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'/' => '/',
                        b'\\' => '\\',
                        b'"' => '"',
                        b'u' => {
                            let mut n = self.hex4()?;
                            if (0xD800..0xDC00).contains(&n) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                // a high half without its low half stands for no character
                                n = if (0xDC00..0xE000).contains(&lo) { 0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00) } else { 0xD800 };
                            }
                            char::from_u32(n).unwrap_or('\u{fffd}')
                        }
                        _ => return self.err("bad escape"),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid utf-8 in string".to_string())
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return self.err("nesting too deep");
        }
        self.ws();
        let Some(&c) = self.b.get(self.i) else { return self.err("unexpected end") };
        match c {
            b'n' => self.lit("null", Value::Null),
            b't' => self.lit("true", Value::Bool(true)),
            b'f' => self.lit("false", Value::Bool(false)),
            b'"' => Ok(Value::Str(self.string()?)),
            b'[' => {
                self.i += 1;
                let mut a = vec![];
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        break;
                    }
                    if !a.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return self.err("expected , or ]");
                        }
                        self.i += 1;
                    }
                    a.push(self.value(depth + 1)?);
                }
                Ok(Value::Arr(a))
            }
            b'{' => {
                self.i += 1;
                let mut kv: Vec<(String, Value)> = vec![];
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        break;
                    }
                    if !kv.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return self.err("expected , or }");
                        }
                        self.i += 1;
                        self.ws();
                    }
                    if self.b.get(self.i) != Some(&b'"') {
                        return self.err("expected a string key");
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("expected :");
                    }
                    self.i += 1;
                    kv.push((k, self.value(depth + 1)?));
                }
                Ok(Value::Obj(kv))
            }
            b'-' | b'0'..=b'9' => {
                let st = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[st..self.i])
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(Value::Num)
                    .ok_or_else(|| format!("bad number at byte {st}"))
            }
            _ => self.err("unexpected character"),
        }
    }
}

pub fn parse(s: &str) -> Result<Value, String> {
    let mut p = Parser { b: s.as_bytes(), i: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.i != p.b.len() {
        return p.err("trailing characters");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_surrogate_pair_is_replaced_not_a_panic() {
        for text in [r#""\ud800\u0041""#, r#""\ud800""#, r#""\udc00""#, r#""\ud800\ud800""#] {
            assert_eq!(parse(text).unwrap(), Value::Str("\u{fffd}".into()), "{text}");
        }
        assert_eq!(parse(r#""\ud83d\ude00""#).unwrap(), Value::Str("😀".into()));
    }

    #[test]
    fn round_trips_nested_values_and_escapes() {
        let v = obj(vec![
            ("a", Value::Arr(vec![num(1), num(2.5), Value::Null, Value::Bool(true)])),
            ("s", string("line1\nline2 \"quoted\" \\ tab\t é 😀")),
            ("o", obj(vec![("k", string("v"))])),
        ]);
        for text in [to_string(&v), to_string_pretty(&v)] {
            assert_eq!(parse(&text).unwrap(), v);
        }
    }

    #[test]
    fn parses_unicode_escapes_and_rejects_garbage() {
        assert_eq!(parse(r#""\u00e9\ud83d\ude00""#).unwrap(), string("é😀"));
        for bad in ["", "{", "[1,", "{\"a\" 1}", "nul", "[1] x", "\"abc", "{\"a\":}"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let deep = "[".repeat(500);
        assert!(parse(&deep).is_err()); // depth cap, no stack overflow
    }

    #[test]
    fn accessors_default_gracefully() {
        let v = parse(r#"{"n": 3, "s": "x", "b": true}"#).unwrap();
        assert_eq!(v.f("n", 0.0), 3.0);
        assert_eq!(v.s("s"), "x");
        assert!(v.b("b"));
        assert_eq!(v.s("missing"), "");
        assert!(v.get("missing").is_none());
    }

    #[test]
    fn readable_output_shows_reports_as_text_and_the_rest_as_json() {
        let v = parse(r#"{"dev_summary":"All pass.\n\n## Root cause\nA \"quote\"","n":3,"ok":true,"short":"x","inner":{"report":"l1\nl2"},"list":[1,2]}"#).unwrap();
        let r = to_string_readable(&v);
        assert!(r.contains("\"dev_summary\":\n    All pass.\n\n    ## Root cause\n    A \"quote\"\n"), "{r}");
        assert!(r.contains("\"n\": 3") && r.contains("\"ok\": true") && r.contains("\"short\": \"x\""), "{r}");
        assert!(r.contains("\"inner\": {\n    \"report\":\n      l1\n      l2\n  }"), "{r}");
        assert!(r.contains("\"list\": [\n    1,\n    2\n  ]"), "{r}");
        assert!(!r.contains("\\n"), "no escaped line breaks: {r}");
        assert_eq!(to_string_readable(&parse(r#"{}"#).unwrap()).trim(), "{}");
        assert_eq!(to_string_readable(&parse(r#""a\nb""#).unwrap()).trim(), "a\nb");
    }
}
