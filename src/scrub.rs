//! Secret scrubbing: nothing that looks like a password or a key may reach the run log.
//!
//! Every event from the runner passes through `Scrubber::event` before the UI stores or shows it, so the
//! log, "Copy log", the node output tab and the final result are all clean. Two kinds of rule:
//! * exact values: the Environment variables marked secret (or whose names say so), whatever the text around them;
//! * shapes: common key and token formats (`sk-…`, `ghp_…`, `Bearer …`), `password=…` style assignments,
//!   JSON fields with a secret-looking name, and PEM private keys.
//!
//! This narrows what can leak, it cannot promise to catch every format. It only covers what Graphelier shows and
//! stores: a tracing backend such as Langfuse receives its data straight from the Python process.

use crate::env::EnvVar;
use crate::json::Value;

pub const HIDDEN: &str = "••••••";

/// Words that make a name or a JSON field a secret holder (compared lower case, `-` and `_` ignored).
const SECRET_WORDS: [&str; 10] = ["password", "passwd", "secret", "token", "apikey", "privatekey", "credential", "authorization", "accesskey", "cookie"];

/// Does this variable or field name hold a secret?
pub fn secret_name(name: &str) -> bool {
    let n: String = name.chars().filter(|c| *c != '_' && *c != '-').flat_map(char::to_lowercase).collect();
    SECRET_WORDS.iter().any(|w| n.contains(w)) || n.ends_with("key") && n.len() > 3
}

/// Does `s` hold something shaped like a known key (`sk-…`, `ghp_…`, …)?
pub fn has_key_shape(s: &str) -> bool {
    prefixed_tokens(s) != s
}

/// Values of the process environment whose names say secret (`secret_name`): what a run inherits from the shell Graphelier
/// was started from (a `From shell` cell, or a key exported in `.zshrc`) and can print without Graphelier having been told.
pub fn environment_secrets() -> Vec<String> {
    std::env::vars().filter(|(k, v)| secret_name(k) && v.trim().len() >= 4).map(|(_, v)| v).collect()
}

/// The values of the variables that must never be shown: marked secret, or with a secret-looking name.
pub fn secret_values(global: &[EnvVar], local: &[EnvVar]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for v in global.iter().chain(local) {
        if (v.secret || secret_name(v.name.trim())) && v.value.trim().len() >= 4 && !out.contains(&v.value) {
            out.push(v.value.clone());
        }
    }
    out
}

#[derive(Clone, Default, Debug)]
pub struct Scrubber {
    /// Longest first, so a value that contains another is replaced whole.
    secrets: Vec<String>,
}

impl Scrubber {
    pub fn new(mut secrets: Vec<String>) -> Self {
        secrets.retain(|s| s.len() >= 4);
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Self { secrets }
    }

    /// `s` with every secret replaced by `••••••`.
    pub fn clean(&self, s: &str) -> String {
        let mut out = s.to_string();
        for secret in &self.secrets {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), HIDDEN);
            }
        }
        let out = pem_blocks(&out);
        let out = prefixed_tokens(&out);
        let out = bearer(&out);
        assignments(&out)
    }

    /// Clean every string in a JSON value, and the value of any field with a secret-looking name.
    pub fn value(&self, v: &mut Value) {
        match v {
            Value::Str(s) => *s = self.clean(s),
            Value::Arr(items) => items.iter_mut().for_each(|i| self.value(i)),
            Value::Obj(fields) => {
                for (k, val) in fields.iter_mut() {
                    if secret_name(k) && matches!(val, Value::Str(s) if !s.is_empty()) {
                        *val = Value::Str(HIDDEN.to_string());
                    } else {
                        self.value(val);
                    }
                }
            }
            _ => {}
        }
    }

    /// A runner event, cleaned.
    pub fn event(&self, e: &Value) -> Value {
        let mut e = e.clone();
        self.value(&mut e);
        e
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '/' | '=')
}

fn boundary_before(chars: &[char], i: usize) -> bool {
    i == 0 || !chars[i - 1].is_ascii_alphanumeric()
}

/// `-----BEGIN … PRIVATE KEY-----` up to its END line (or the end of the text).
fn pem_blocks(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("-----BEGIN ") {
        let after = &rest[i..];
        let header_end = after[11..].find("-----").map(|h| h + 11 + 5);
        match header_end {
            Some(h) if after[..h].contains("PRIVATE KEY") => {
                out.push_str(&rest[..i]);
                out.push_str(HIDDEN);
                let tail = &after[h..];
                rest = match tail.find("-----END ") {
                    Some(e) => {
                        let end_marker = &tail[e + 9..];
                        match end_marker.find("-----") {
                            Some(x) => &end_marker[x + 5..],
                            None => "",
                        }
                    }
                    None => "",
                };
            }
            _ => {
                out.push_str(&rest[..i + 11]);
                rest = &rest[i + 11..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Keys with a recognisable prefix: (prefix, shortest tail that makes it a key).
const PREFIXES: [(&str, usize); 8] = [("sk-", 16), ("ghp_", 20), ("gho_", 20), ("github_pat_", 20), ("xoxb-", 10), ("xoxp-", 10), ("AKIA", 16), ("AIza", 30)];

fn prefixed_tokens(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        if boundary_before(&chars, i) {
            for (prefix, min_tail) in PREFIXES {
                let p: Vec<char> = prefix.chars().collect();
                if chars[i..].starts_with(&p) {
                    let tail = chars[i + p.len()..].iter().take_while(|c| is_token_char(**c)).count();
                    if tail >= min_tail {
                        out.push_str(HIDDEN);
                        i += p.len() + tail;
                        continue 'outer;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `Bearer abc…` (the scheme in an Authorization header).
fn bearer(s: &str) -> String {
    let lower = s.to_ascii_lowercase(); // same byte offsets as `s`
    let mut out = String::new();
    let mut pos = 0;
    while let Some(found) = lower[pos..].find("bearer ") {
        let start = pos + found;
        let tok_start = start + 7;
        let tail = s[tok_start..].chars().take_while(|c| is_token_char(*c)).map(char::len_utf8).sum::<usize>();
        if tail >= 12 && boundary_before(&s.chars().collect::<Vec<_>>(), s[..start].chars().count()) {
            out.push_str(&s[pos..tok_start]);
            out.push_str(HIDDEN);
            pos = tok_start + tail;
        } else {
            out.push_str(&s[pos..tok_start]);
            pos = tok_start;
        }
    }
    out.push_str(&s[pos..]);
    out
}

/// `password=hunter2`, `API_KEY: "abc"`, `--token abc` style assignments: the value is replaced.
fn assignments(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        // a word that is (or ends in) a secret name
        if chars[i].is_ascii_alphabetic() && boundary_before(&chars, i) {
            let word_len = chars[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_' || **c == '-').count();
            let word: String = chars[i..i + word_len].iter().collect();
            if secret_name(&word) {
                let mut j = i + word_len;
                let mut k = j;
                while k < chars.len() && matches!(chars[k], ' ' | '"' | '\'') {
                    k += 1;
                }
                if k < chars.len() && matches!(chars[k], '=' | ':') {
                    k += 1;
                    while k < chars.len() && matches!(chars[k], ' ' | '"' | '\'') {
                        k += 1;
                    }
                    let is_value_char = |c: &char| !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | ';' | '}' | ')');
                    let mut val = chars[k..].iter().take_while(|c| is_value_char(c)).count();
                    // `Authorization: Bearer abc`: the scheme is not the secret, the token after it is.
                    let scheme: String = chars[k..k + val].iter().collect::<String>().to_ascii_lowercase();
                    if matches!(scheme.as_str(), "bearer" | "basic" | "token") && chars.get(k + val) == Some(&' ') {
                        out.extend(&chars[i..k + val + 1]);
                        k += val + 1;
                        val = chars[k..].iter().take_while(|c| is_value_char(c)).count();
                        out.push_str(HIDDEN);
                        i = k + val;
                        continue;
                    }
                    if val >= 1 {
                        out.extend(&chars[i..k]);
                        out.push_str(HIDDEN);
                        i = k + val;
                        continue;
                    }
                }
                j = j.max(i + 1);
                out.extend(&chars[i..j]);
                i = j;
                continue;
            }
            out.extend(&chars[i..i + word_len]);
            i += word_len;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_exported_in_the_shell_are_masked_even_when_no_profile_names_them() {
        let name = format!("GRAPHLR_TEST_SCRUB_TOKEN_{}", std::process::id());
        std::env::set_var(&name, "shell-held-value-9876");
        let all: Vec<String> = environment_secrets().into_iter().chain(secret_values(&[], &[])).collect();
        assert!(all.iter().any(|v| v == "shell-held-value-9876"));
        let s = Scrubber::new(all);
        assert!(!s.clean("oops shell-held-value-9876 leaked").contains("shell-held-value-9876"));
        std::env::remove_var(&name);
    }
    use crate::json;

    fn sc(secrets: &[&str]) -> Scrubber {
        Scrubber::new(secrets.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn exact_secret_values_are_replaced_everywhere_longest_first() {
        let s = sc(&["abcd1234", "abcd1234-extra"]);
        assert_eq!(s.clean("key abcd1234-extra and abcd1234."), format!("key {HIDDEN} and {HIDDEN}."));
        assert_eq!(sc(&["ab"]).clean("ab"), "ab", "too short to be a secret: not replaced");
        assert_eq!(sc(&[]).clean("plain text"), "plain text");
    }

    #[test]
    fn known_key_shapes_are_hidden_but_ordinary_words_stay() {
        let s = sc(&[]);
        assert_eq!(s.clean("export OPENAI=sk-proj-abcdefghijklmnop1234"), format!("export OPENAI={HIDDEN}"));
        assert_eq!(s.clean("token ghp_abcdefghijklmnopqrstuvwx ok"), format!("token {HIDDEN} ok"));
        assert_eq!(s.clean("id AKIAABCDEFGHIJKLMNOP end"), format!("id {HIDDEN} end"));
        assert_eq!(s.clean("sk-short"), "sk-short", "a prefix alone is not a key");
        assert_eq!(s.clean("task-force and ask-me"), "task-force and ask-me", "sk- inside a word is not a key");
        assert_eq!(s.clean("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.abc.def"), format!("Authorization: Bearer {HIDDEN}"));
        assert_eq!(s.clean("a bearer of news"), "a bearer of news");
    }

    #[test]
    fn assignments_and_flags_hide_the_value_only() {
        let s = sc(&[]);
        assert_eq!(s.clean("password=hunter2 user=bob"), format!("password={HIDDEN} user=bob"));
        assert_eq!(s.clean(r#"{"api_key": "abc123", "name": "x"}"#), format!(r#"{{"api_key": "{HIDDEN}", "name": "x"}}"#));
        assert_eq!(s.clean("curl --token abc"), "curl --token abc", "a flag with a space is not guessed");
        assert_eq!(s.clean("DB_PASSWORD: s3cret!"), format!("DB_PASSWORD: {HIDDEN}"));
        assert_eq!(s.clean("the password is long"), "the password is long");
        assert_eq!(s.clean("monkey=banana"), format!("monkey={HIDDEN}"), "names ending in key count: better too much than a leak");
    }

    #[test]
    fn private_key_blocks_are_removed_whole() {
        let s = sc(&[]);
        let text = "before\n-----BEGIN RSA PRIVATE KEY-----\nMIIabc\ndef\n-----END RSA PRIVATE KEY-----\nafter";
        assert_eq!(s.clean(text), format!("before\n{HIDDEN}\nafter"));
        assert_eq!(s.clean("-----BEGIN CERTIFICATE-----\nabc"), "-----BEGIN CERTIFICATE-----\nabc", "certificates are public");
        assert_eq!(s.clean("-----BEGIN PRIVATE KEY-----\ncut off"), HIDDEN, "no end marker: to the end");
    }

    #[test]
    fn events_are_cleaned_in_every_field_and_secret_named_fields_are_hidden() {
        let s = sc(&["hunter2hunter2"]);
        let e = json::parse(r#"{"event":"tool_end","tool":"bash","output":"login hunter2hunter2 ok","update":{"password":"x","note":["see hunter2hunter2"],"n":3}}"#).unwrap();
        let clean = json::to_string(&s.event(&e));
        assert!(!clean.contains("hunter2hunter2"), "{clean}");
        assert!(clean.contains(&format!(r#""password":"{HIDDEN}""#)), "{clean}");
        assert!(clean.contains(r#""n":3"#) && clean.contains("login"), "everything else is kept: {clean}");
    }

    #[test]
    fn which_variables_count_as_secret() {
        assert!(secret_name("OPENAI_API_KEY") && secret_name("DB_PASSWORD") && secret_name("github-token") && secret_name("MY_SECRET"));
        assert!(!secret_name("LLM_MODEL") && !secret_name("OPENAI_BASE_URL") && !secret_name("key"));
        let global = vec![EnvVar::new("OPENAI_API_KEY", "sk-aaaa-bbbb", true), EnvVar::new("LLM_MODEL", "gpt-x", false), EnvVar::new("PLAIN_NOTE", "notes!", true)];
        let local = vec![EnvVar::new("DB_PASSWORD", "pw12", false), EnvVar::new("EMPTY_TOKEN", "", true), EnvVar::new("SHORT_TOKEN", "ab", true)];
        assert_eq!(secret_values(&global, &local), ["sk-aaaa-bbbb", "notes!", "pw12"]);
    }

    #[test]
    fn nasty_input_never_panics() {
        let s = sc(&["abcd"]);
        for t in ["", "•••", "-----BEGIN ", "-----BEGIN PRIVATE KEY", "bearer ", "Bearer é€漢字漢字漢字漢字漢字", "password=", "password:\"", "= : =", "sk-", "日本語 token=日本語"] {
            let _ = s.clean(t);
        }
    }
}
