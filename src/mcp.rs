//! MCP servers as a tool source (plan item 2.7): a workflow lists servers, an agent enables one with the tool entry
//! `mcp:<server>` and gets every tool the server offers (or the ones the server's `tools` list keeps). The tools are
//! listed when the agent is first built (LangChain's MCP adapters, `langchain-mcp-adapters`) and wrapped so Graphelier's
//! synchronous nodes can call them (`nodegen::MCP_HELPER`, the same text in `tools/graphelier_run.py`).
//!
//! Secrets never live here: a stdio server gets the **names** of the variables passed on to it, an HTTP server's
//! header values may name variables (`Bearer $GITHUB_TOKEN`), expanded from the run's environment when it starts.
//! A literal secret in a header, the URL, the command or its arguments is a problem that stops a run (`problems`, the same rule in
//! `graphelier_run.py`), and [`McpServer::cleaned`] keeps it out of everything that is written: project and settings
//! files, the share file and generated Python.

use crate::json::{obj, string, Value};
use crate::model::is_py_ident;
use crate::nodegen::py_str;
use std::net::IpAddr;

/// The prefix of an agent's tool entry that enables a server: `mcp:github`.
pub const PREFIX: &str = "mcp:";

/// How Graphelier talks to the server.
pub const TRANSPORTS: &[&str] = &["stdio", "http"];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct McpServer {
    /// What agents use (`mcp:<name>`); a Python name.
    pub name: String,
    /// `stdio` (Graphelier starts `command args`) or `http` (streamable HTTP; HTTPS remote, loopback HTTP for development).
    pub transport: String,
    pub command: String,
    pub args: Vec<String>,
    /// stdio: names of environment variables passed on to the server (besides MCP's safe defaults such as PATH, HOME).
    pub env: Vec<String>,
    pub url: String,
    /// http: `(header, value)`; `$VAR` / `${VAR}` in a value is read from the environment at run time.
    pub headers: Vec<(String, String)>,
    /// Only these tools of the server (empty = all).
    pub tools: Vec<String>,
    /// One session for the whole process instead of one per call, for servers that keep state between calls.
    pub keep_session: bool,
    /// Also give agents a tool that reads the server's resources.
    pub resources: bool,
    /// Also give agents a tool that fills in the server's prompts.
    pub prompts: bool,
}

impl McpServer {
    pub fn new(name: &str) -> Self {
        McpServer { name: name.into(), transport: "stdio".into(), ..Default::default() }
    }

    /// What is wrong with the server; the runtime's `mcp_problems` has the same texts.
    pub fn problems(&self) -> Vec<String> {
        let n = &self.name;
        let mut out = vec![];
        if !is_py_ident(n) {
            out.push(format!("MCP server “{n}” is not a valid name (letters, digits and _)"));
        }
        match self.transport.as_str() {
            "stdio" if self.command.trim().is_empty() => out.push(format!("MCP server “{n}”: a stdio server needs a command")),
            "http" if self.url.trim().is_empty() => out.push(format!("MCP server “{n}”: an http server needs a URL")),
            "stdio" | "http" => {}
            t => out.push(format!("MCP server “{n}”: transport “{t}” is not stdio or http")),
        }
        for v in &self.env {
            if !is_env_name(v) {
                out.push(format!("MCP server “{n}”: “{v}” is not an environment variable name"));
            }
        }
        for (h, _) in &self.headers {
            if h.trim().is_empty() || h.contains(':') {
                out.push(format!("MCP server “{n}”: header “{h}” is not a header name"));
            }
        }
        let (_, secrets) = self.cleaned();
        for s in secrets {
            out.push(match s {
                Secret::Header(h) => format!("MCP server “{n}”: header “{h}” holds a literal secret; write it as $VARIABLE (it is saved as ${{{}}})", upper_snake(&h)),
                Secret::Url => format!("MCP server “{n}”: the URL holds a secret; pass it in a header as $VARIABLE (it is left out of saved files)"),
                Secret::Command => format!("MCP server “{n}”: the command holds a literal secret; pass it on as a variable (it is left out of saved files)"),
                Secret::Arg(i) => format!("MCP server “{n}”: argument {i} holds a literal secret; pass it on as a variable (it is left out of saved files)"),
            });
        }
        if self.transport == "http" && !self.url.trim().is_empty() {
            if let Some(problem) = http_url_problem(&self.url) {
                out.push(format!("MCP server “{n}”: {problem}"));
            }
        }
        out
    }

    /// The server without its literal secrets, and where they were. A header becomes `$HEADER_NAME` (a scheme word
    /// such as `Bearer` stays); the URL loses its user and password, and secret query values; an argument keeps its flag (`--api-key=REMOVED`).
    pub fn cleaned(&self) -> (McpServer, Vec<Secret>) {
        let mut s = self.clone();
        let mut found = vec![];
        for (h, v) in &mut s.headers {
            if literal_secret(h, v) {
                let var = upper_snake(h);
                let scheme = v.trim().split_once(' ').map(|(w, _)| w).filter(|w| SCHEMES.contains(&w.to_ascii_lowercase().as_str()));
                *v = match scheme {
                    Some(w) => format!("{w} ${{{var}}}"),
                    None => format!("${{{var}}}"),
                };
                found.push(Secret::Header(h.clone()));
            }
        }
        if let Some(url) = clean_url(&s.url) {
            s.url = url;
            found.push(Secret::Url);
        }
        if s.transport != "http" {
            if crate::scrub::has_key_shape(&s.command) {
                s.command = REMOVED.into();
                found.push(Secret::Command);
            }
            for i in 0..self.args.len() {
                let before = if i == 0 { "" } else { &self.args[i - 1] };
                if let Some(clean) = clean_arg(before, &self.args[i]) {
                    s.args[i] = clean;
                    found.push(Secret::Arg(i + 1));
                }
            }
        }
        (s, found)
    }

    /// Variables the server reads from the environment: the ones passed on, and those named in header values.
    pub fn vars(&self) -> Vec<String> {
        let mut out: Vec<String> = self.env.iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
        for (_, value) in &self.headers {
            let b = value.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'$' {
                    let start = i + 1 + usize::from(b.get(i + 1) == Some(&b'{'));
                    let end = (start..b.len()).find(|&j| !(b[j].is_ascii_alphanumeric() || b[j] == b'_')).unwrap_or(b.len());
                    if end > start && !b[start].is_ascii_digit() {
                        let v = value[start..end].to_string();
                        if !out.contains(&v) {
                            out.push(v);
                        }
                    }
                    i = end.max(i + 1);
                } else {
                    i += 1;
                }
            }
        }
        out
    }

    /// The server as a Python dict literal for `_mcp_tools` (the generated module); the runtime builds the same dict.
    pub fn py(&self) -> String {
        let (s, _) = self.cleaned();
        let list = |v: &[String]| format!("[{}]", v.iter().map(|s| py_str(s.trim())).collect::<Vec<_>>().join(", "));
        let args: Vec<String> = s.args.iter().filter(|a| !a.trim().is_empty()).cloned().collect();
        let env: Vec<String> = s.env.iter().filter(|v| !v.trim().is_empty()).cloned().collect();
        let tools: Vec<String> = s.tools.iter().filter(|v| !v.trim().is_empty()).cloned().collect();
        let extra: String = [("session", s.keep_session), ("resources", s.resources), ("prompts", s.prompts)].iter().filter(|(_, on)| *on).map(|(k, _)| format!(", \"{k}\": True")).collect();
        if s.transport == "http" {
            let headers: Vec<String> = s.headers.iter().map(|(h, v)| format!("{}: {}", py_str(h.trim()), py_str(v))).collect();
            format!("{{\"transport\": \"http\", \"url\": {}, \"headers\": {{{}}}, \"tools\": {}{extra}}}", py_str(s.url.trim()), headers.join(", "), list(&tools))
        } else {
            format!("{{\"transport\": \"stdio\", \"command\": {}, \"args\": [{}], \"env\": {}, \"tools\": {}{extra}}}", py_str(s.command.trim()), args.iter().map(|a| py_str(a)).collect::<Vec<_>>().join(", "), list(&env), list(&tools))
        }
    }

    pub fn to_json(&self) -> Value {
        let (s, _) = self.cleaned();
        let strs = |v: &[String]| Value::Arr(v.iter().map(|s| string(s)).collect());
        let mut e = vec![("name", string(&s.name)), ("transport", string(&s.transport))];
        if s.transport == "http" {
            e.push(("url", string(&s.url)));
            if !s.headers.is_empty() {
                e.push(("headers", Value::Arr(s.headers.iter().map(|(h, v)| obj(vec![("name", string(h)), ("value", string(v))])).collect())));
            }
        } else {
            e.push(("command", string(&s.command)));
            e.push(("args", strs(&s.args)));
            if !s.env.is_empty() {
                e.push(("env", strs(&s.env)));
            }
        }
        if !s.tools.is_empty() {
            e.push(("tools", strs(&s.tools)));
        }
        for (k, on) in [("keep_session", s.keep_session), ("resources", s.resources), ("prompts", s.prompts)] {
            if on {
                e.push((k, Value::Bool(true)));
            }
        }
        obj(e)
    }

    pub fn from_json(v: &Value) -> McpServer {
        let strs = |k: &str| v.get(k).map_or(&[][..], Value::arr).iter().filter_map(|s| s.str().map(str::to_string)).collect::<Vec<_>>();
        let transport = v.s("transport");
        McpServer {
            name: v.s("name"),
            transport: if transport.is_empty() { "stdio".into() } else { transport },
            command: v.s("command"),
            args: strs("args"),
            env: strs("env"),
            url: v.s("url"),
            headers: v.get("headers").map_or(&[][..], Value::arr).iter().map(|h| (h.s("name"), h.s("value"))).collect(),
            tools: strs("tools"),
            keep_session: v.b("keep_session"),
            resources: v.b("resources"),
            prompts: v.b("prompts"),
        }
    }
}

/// MCP credentials may travel over HTTP only to a loopback development server. Remote endpoints must use HTTPS.
fn http_url_problem(url: &str) -> Option<&'static str> {
    if url.chars().any(char::is_whitespace) || url.contains('\\') {
        return Some("the URL contains whitespace or a backslash");
    }
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else { return Some("the URL must use https, or http for a loopback server") };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Some("the URL must use https, or http for a loopback server");
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Some("the URL needs a host and cannot contain user information");
    }
    if url.contains('#') {
        return Some("the URL cannot contain a fragment");
    }
    let host = if authority.starts_with('[') {
        let Some(end) = authority.find(']') else { return Some("the URL has an invalid host") };
        if authority[1..end].parse::<std::net::Ipv6Addr>().is_err() {
            return Some("the URL has an invalid host");
        }
        let tail = &authority[end + 1..];
        if !tail.is_empty() {
            let Some(port) = tail.strip_prefix(':') else { return Some("the URL has an invalid port") };
            if port.parse::<u16>().ok().filter(|p| *p > 0).is_none() {
                return Some("the URL has an invalid port");
            }
        }
        &authority[1..end]
    } else {
        if let Some((host, port)) = authority.split_once(':') {
            if port.parse::<u16>().ok().filter(|p| *p > 0).is_none() {
                return Some("the URL has an invalid port");
            }
            host
        } else {
            authority
        }
    };
    if host.is_empty() || host.contains('[') || host.contains(']') || host.starts_with('.') {
        return Some("the URL has an invalid host or port");
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let loopback = host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if scheme == "http" && !loopback {
        return Some("remote MCP URLs must use https; http is allowed only for localhost or a loopback address");
    }
    None
}

/// Where a literal secret was found.
#[derive(Clone, Debug, PartialEq)]
pub enum Secret {
    Header(String),
    Url,
    Command,
    /// Which argument, counted from 1.
    Arg(usize),
}

/// What stands in saved files where a secret was.
const REMOVED: &str = "REMOVED";

/// Words that may stand next to a `$VARIABLE` in a secret header.
const SCHEMES: [&str; 7] = ["bearer", "basic", "token", "apikey", "key", "digest", "bot"];

fn upper_snake(h: &str) -> String {
    let s: String = h.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{s}")
    } else {
        s
    }
}

/// Does the value name at least one variable and hold nothing else but scheme words and `name=`?
fn only_references(value: &str) -> bool {
    let mut rest = String::new();
    let (mut refs, mut i) = (0, 0);
    let b = value.as_bytes();
    while i < value.len() {
        if b[i] == b'$' {
            let braced = b.get(i + 1) == Some(&b'{');
            let start = i + 1 + usize::from(braced);
            let end = (start..b.len()).find(|&j| !(b[j].is_ascii_alphanumeric() || b[j] == b'_')).unwrap_or(b.len());
            if end > start && !b[start].is_ascii_digit() && (!braced || b.get(end) == Some(&b'}')) {
                refs += 1;
                rest.push(' ');
                i = end + usize::from(braced);
                continue;
            }
        }
        let c = value[i..].chars().next().unwrap_or(' ');
        rest.push(c);
        i += c.len_utf8();
    }
    refs > 0 && rest.split(|c: char| c.is_whitespace() || c == ';').all(|w| w.is_empty() || w.ends_with('=') || SCHEMES.contains(&w.to_ascii_lowercase().as_str()))
}

fn literal_secret(header: &str, value: &str) -> bool {
    let secret_header = crate::scrub::secret_name(header.trim()) || header.to_ascii_lowercase().contains("auth");
    !value.trim().is_empty() && (crate::scrub::has_key_shape(value) || secret_header && !only_references(value))
}

/// Ends of a flag or variable name whose value is a secret. Narrower than `scrub::secret_name`, which also takes
/// `--max-tokens` and `--sort-key`: a finding here stops the run.
const SECRET_FLAGS: [&str; 10] = ["password", "passwd", "secret", "token", "apikey", "accesskey", "privatekey", "secretkey", "authkey", "authorization"];

fn secret_flag(flag: &str) -> bool {
    let name: String = flag.chars().filter(|c| !matches!(c, '-' | '_')).flat_map(char::to_lowercase).collect();
    SECRET_FLAGS.iter().any(|end| name.ends_with(end))
}

/// Is it the secret itself, not a variable, the name of one, a file or a switch?
fn literal_value(value: &str) -> bool {
    let v = value.trim();
    let names_variable = crate::scrub::secret_name(v) && v.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let elsewhere = ["$", "/", "./", "../", "~"].iter().any(|s| v.starts_with(s)) || [".json", ".pem", ".key", ".txt"].iter().any(|s| v.ends_with(s));
    !matches!(v, "" | REMOVED | "true" | "false") && !elsewhere && !names_variable
}

/// An argument of a stdio server without its secret, or `None` when it holds none; `before` is the argument before it.
/// `graphelier_run.py` `_secret_arg` is the same rule.
fn clean_arg(before: &str, arg: &str) -> Option<String> {
    let assigned = arg.split_once('=');
    let header = match assigned {
        _ if matches!(before, "-H" | "--header") => Some(("", arg)),
        Some(("--header", value)) => Some(("--header=", value)),
        _ => None,
    };
    if let Some((lead, (name, value))) = header.and_then(|(lead, h)| Some((lead, h.split_once(':')?))) {
        if literal_secret(name, value) {
            return Some(format!("{lead}{name}:${{{}}}", upper_snake(name)));
        }
    }
    if let Some((flag, value)) = assigned {
        let plain = !flag.is_empty() && flag.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if plain && secret_flag(flag) && literal_value(value) {
            return Some(format!("{flag}={REMOVED}"));
        }
    }
    if before.starts_with('-') && !before.contains('=') && !arg.starts_with('-') && secret_flag(before) && literal_value(arg) {
        return Some(REMOVED.into());
    }
    if let Some((scheme, rest)) = arg.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if let Some((user, _)) = authority.rsplit_once('@') {
            // `ssh://git@host` is only a user name; on the web a name alone can be a token
            let web = ["http", "https"].iter().any(|s| scheme.to_ascii_lowercase().ends_with(s));
            let secret = user.split_once(':').map_or(web && !user.starts_with('$'), |(_, password)| !password.starts_with('$'));
            if secret {
                return clean_url(arg);
            }
            // the rest of the address is looked at without the login, which stays
            let lead = scheme.len() + 3 + user.len() + 1;
            let clean = clean_url(&format!("{scheme}://{}", &arg[lead..]));
            if let Some(clean) = clean {
                return Some(clean.replacen("://", &format!("://{user}@"), 1));
            }
        } else if let Some(clean) = clean_url(arg) {
            return Some(clean);
        }
    }
    crate::scrub::has_key_shape(arg).then(|| REMOVED.to_string())
}

/// The URL without its secrets, or `None` when it holds none.
fn clean_url(url: &str) -> Option<String> {
    let mut out = url.to_string();
    if let Some(start) = out.find("://").map(|i| i + 3) {
        let end = out[start..].find(['/', '?', '#']).map_or(out.len(), |i| start + i);
        if let Some(at) = out[start..end].rfind('@') {
            out.replace_range(start..start + at + 1, "");
        }
    }
    if let Some(q) = out.find('?') {
        let end = out[q..].find('#').map_or(out.len(), |i| q + i);
        let query: Vec<String> = out[q + 1..end]
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((k, v)) if !v.is_empty() && v != "REMOVED" && (crate::scrub::secret_name(k) || ["auth", "sig", "signature"].contains(&k.to_ascii_lowercase().as_str())) => format!("{k}=REMOVED"),
                _ => pair.to_string(),
            })
            .collect();
        out.replace_range(q + 1..end, &query.join("&"));
    }
    if crate::scrub::has_key_shape(&out) {
        out = crate::scrub::Scrubber::default().clean(&out);
    }
    (out != url).then_some(out)
}

fn is_env_name(v: &str) -> bool {
    let v = v.trim();
    !v.is_empty() && !v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn list_to_json(servers: &[McpServer]) -> Value {
    Value::Arr(servers.iter().map(McpServer::to_json).collect())
}

/// Puts the servers into a workflow file's top-level object, before "nodes"; nothing when there are none (older files stay
/// byte-identical).
pub fn put(v: &mut Value, servers: &[McpServer]) {
    if let (Value::Obj(kv), false) = (v, servers.is_empty()) {
        let at = kv.iter().position(|(k, _)| k == "nodes").unwrap_or(kv.len());
        kv.insert(at, ("mcp_servers".into(), list_to_json(servers)));
    }
}

pub fn list_from_json(v: Option<&Value>) -> Vec<McpServer> {
    v.map_or(&[][..], Value::arr).iter().map(McpServer::from_json).collect()
}

/// The server an agent's tool entry enables (`mcp:github` -> `github`).
pub fn server_of(tool: &str) -> Option<&str> {
    tool.strip_prefix(PREFIX).map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "the URL contains whitespace or a backslash";
    const SCHEME: &str = "the URL must use https, or http for a loopback server";
    const HOST: &str = "the URL needs a host and cannot contain user information";
    const FRAGMENT: &str = "the URL cannot contain a fragment";
    const BAD_HOST: &str = "the URL has an invalid host";
    const PORT: &str = "the URL has an invalid port";
    const HOST_OR_PORT: &str = "the URL has an invalid host or port";
    const REMOTE: &str = "remote MCP URLs must use https; http is allowed only for localhost or a loopback address";

    /// Every part of the address rule, one address each.
    const URLS: &[(&str, Option<&str>)] = &[
        ("https://example.test/mcp", None),
        ("HTTPS://Example.Test:443/mcp?page=2", None),
        ("https://example.test:65535", None),
        ("https://[2001:db8::1]/mcp", None),
        ("http://localhost:3000/mcp", None),
        ("http://LocalHost./mcp", None),
        ("http://api.localhost/mcp", None),
        ("http://127.0.0.1:8000/mcp", None),
        ("http://127.8.8.8/mcp", None),
        ("http://[::1]:8000/mcp", None),
        ("http://example.test/mcp", Some(REMOTE)),
        ("http://10.0.0.1/mcp", Some(REMOTE)),
        ("http://0.0.0.0/mcp", Some(REMOTE)),
        ("http://[::ffff:127.0.0.1]/mcp", Some(REMOTE)),
        ("http://localhost.example.test/mcp", Some(REMOTE)),
        ("http://127.0.0.1.example.test/mcp", Some(REMOTE)),
        ("example.test/mcp", Some(SCHEME)),
        ("ftp://example.test/mcp", Some(SCHEME)),
        ("https:example.test", Some(SCHEME)),
        ("https://", Some(HOST)),
        ("https:///mcp", Some(HOST)),
        ("https://user@example.test/mcp", Some(HOST)),
        ("http://localhost@example.test/", Some(HOST)),
        ("https://example.test/mcp#tools", Some(FRAGMENT)),
        ("https://example.test/mcp#", Some(FRAGMENT)),
        ("https://example.test/a b", Some(SPACE)),
        (" https://example.test", Some(SPACE)),
        ("https://example.test\\@evil.test", Some(SPACE)),
        ("https://example.test:0/", Some(PORT)),
        ("https://example.test:65536/", Some(PORT)),
        ("https://example.test:abc/", Some(PORT)),
        ("https://example.test:/", Some(PORT)),
        ("https://[::1]8000/", Some(PORT)),
        ("https://[::1]:0/", Some(PORT)),
        ("https://[::1/", Some(BAD_HOST)),
        ("https://[localhost]/", Some(BAD_HOST)),
        ("https://[fe80::1%25en0]/", Some(BAD_HOST)),
        ("https://.example.test/", Some(HOST_OR_PORT)),
        ("https://:443/", Some(HOST_OR_PORT)),
        ("https://ex]ample.test/", Some(HOST_OR_PORT)),
    ];

    #[test]
    fn each_part_of_the_address_rule_holds() {
        for (url, expected) in URLS {
            assert_eq!(http_url_problem(url), *expected, "{url}");
        }
    }

    /// The rule is written twice: here for the editor, and in `nodegen::MCP_HELPER`, the same text in the runtime, for
    /// runs. Both give the same answer in the same words, and a run refuses the address before it connects.
    #[test]
    fn generated_code_and_the_runtime_refuse_the_same_addresses() {
        // the two LangChain packages are stubbed: a refused address never reaches them
        const PY: &str = r#"
import importlib.util, json, sys, types
s = importlib.util.spec_from_file_location("r", sys.argv[1]); r = importlib.util.module_from_spec(s); s.loader.exec_module(r)
for name in ["langchain_mcp_adapters", "langchain_mcp_adapters.client", "langchain_core", "langchain_core.tools"]:
    sys.modules[name] = types.ModuleType(name)
sys.modules["langchain_mcp_adapters.client"].MultiServerMCPClient = lambda servers: None
sys.modules["langchain_core.tools"].StructuredTool = None
urls = json.loads(sys.argv[2])
def refused(url):
    try:
        r._mcp_tools("web", {"transport": "http", "url": url})
    except ValueError as e:
        return str(e)
bad = [u for u in urls if r._mcp_url_problem(u)]
print(json.dumps([[r._mcp_url_problem(u) or "" for u in urls], [refused(u) or "" for u in bad]]))
"#;
        let runtime = format!("{}/tools/graphelier_run.py", env!("CARGO_MANIFEST_DIR"));
        let urls = crate::json::to_string(&Value::Arr(URLS.iter().map(|(url, _)| string(url)).collect()));
        let Ok(out) = std::process::Command::new("python3").args(["-B", "-c", PY, &runtime, &urls]).output() else { return };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let answers = crate::json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        let words = |i: usize| answers.arr()[i].arr().iter().map(|v| v.str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(words(0), URLS.iter().map(|(_, problem)| problem.unwrap_or_default().to_string()).collect::<Vec<_>>());
        assert_eq!(words(1), URLS.iter().filter_map(|(_, problem)| problem.map(|p| format!("MCP server web: {p}"))).collect::<Vec<_>>());
    }

    #[test]
    fn a_literal_secret_is_a_problem_and_is_never_written() {
        let mut s = McpServer::new("web");
        s.transport = "http".into();
        s.url = "https://me:pw1234@example.test/mcp?api_key=abc123&page=2".into();
        s.headers = vec![
            ("Authorization".into(), "Bearer abc$def".into()),
            ("X-Auth".into(), "token123".into()),
            ("X-Org".into(), "sk-abcdefghijklmnopqrstuvwx".into()),
            ("Cookie".into(), "session=${SID}".into()),
            ("X-Api-Key".into(), "$KEY".into()),
        ];
        let problems = s.problems();
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert!(problems[0].contains("Authorization") && problems[0].contains("${AUTHORIZATION}"), "{problems:?}");
        let mut g = crate::model::Graph::default();
        g.mcp_servers = vec![s.clone()];
        let written = [s.py(), crate::project::to_json(&g, "x", ""), problems.join("\n")];
        for text in &written {
            for secret in ["pw1234", "abc123", "abc$def", "token123", "sk-abc"] {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
        let (clean, _) = s.cleaned();
        assert_eq!(clean.url, "https://example.test/mcp?api_key=REMOVED&page=2");
        assert_eq!(clean.headers[0].1, "Bearer ${AUTHORIZATION}");
        assert_eq!(clean.headers[3].1, "session=${SID}");
        assert!(clean.problems().is_empty(), "{:?}", clean.problems());
    }

    /// The arguments of a server, and which of them (from 1) hold a secret.
    const ARGS: [(&[&str], &[usize]); 20] = [
        (&["-y", "srv", "--api-key", "abc123"], &[4]),
        (&["--api-key=abc123", "--token=x y"], &[1, 2]),
        (&["-e", "GITHUB_TOKEN=abc123", "image"], &[2]),
        (&["-c", "API_KEY=abc123 npx srv"], &[2]),
        (&["sk-abcdefghijklmnopqrstuvwx"], &[1]),
        (&["postgres://me:pw1234@db/x"], &[1]),
        (&["https://me@example.test/mcp?api_key=abc123"], &[1]),
        (&["--url=https://example.test/?token=abc123"], &[1]),
        (&["--header", "Authorization: Bearer abc123"], &[2]),
        (&["--header=X-Api-Key: abc123"], &[1]),
        // no secret
        (&["--api-key", "$KEY", "--token=${TOKEN}"], &[]),
        (&["-e", "GITHUB_TOKEN", "image"], &[]),
        (&["--token", "GITHUB_TOKEN"], &[]),
        (&["--max-tokens", "100", "--sort-key", "name"], &[]),
        (&["--token", "--verbose", "--use-token", "true"], &[]),
        (&["--private-key", "~/id.pem", "--secret=/run/secret"], &[]),
        (&["postgres://me:$PW@db/x", "ssh://git@host/x", "postgres://me@db/x"], &[]),
        (&["--header", "Authorization: Bearer ${AUTH}", "-v", "/a/token:/b"], &[]),
        (&["", "-y", "@scope/server-files", "/Users/me/docs"], &[]),
        (&["https://example.test/mcp?page=2", "--x=1"], &[]),
    ];

    #[test]
    fn a_literal_secret_in_an_argument_is_a_problem_and_is_never_written() {
        for (args, expected) in ARGS {
            let mut s = McpServer { command: "npx".into(), args: args.iter().map(|a| a.to_string()).collect(), ..McpServer::new("srv") };
            let (clean, found) = s.cleaned();
            assert_eq!(found, expected.iter().map(|i| Secret::Arg(*i)).collect::<Vec<_>>(), "{args:?}");
            assert_eq!(s.problems().len(), expected.len(), "{args:?}");
            for text in [s.py(), crate::json::to_string_pretty(&s.to_json()), s.problems().join("\n")] {
                assert!(!["abc123", "pw1234", "sk-abc", "x y"].iter().any(|secret| text.contains(secret)), "{text}");
            }
            assert!(clean.problems().is_empty(), "what is saved opens without a problem: {:?}", clean.args);
            s.transport = "http".into();
            assert!(s.cleaned().1.is_empty(), "an http server has no arguments");
        }
        let s = McpServer { command: "srv sk-abcdefghijklmnopqrstuvwx".into(), ..McpServer::new("srv") };
        assert_eq!(s.cleaned().1, [Secret::Command]);
        assert!(!s.py().contains("sk-abc"));
    }

    #[test]
    fn the_runtime_finds_the_same_secrets_in_arguments() {
        let py = "python3";
        if std::process::Command::new(py).arg("--version").output().is_err() {
            return;
        }
        let script = "import importlib.util, json, sys\ns = importlib.util.spec_from_file_location('r', sys.argv[1]); r = importlib.util.module_from_spec(s); s.loader.exec_module(r)\nprint(json.dumps([[i + 1 for i, a in enumerate(args) if r._secret_arg(args[i - 1] if i else '', a)] for args in json.loads(sys.argv[2])]))";
        let given = Value::Arr(ARGS.iter().map(|(args, _)| Value::Arr(args.iter().map(|a| string(a)).collect())).collect());
        let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/graphelier_run.py");
        let out = std::process::Command::new(py).args(["-B", "-c", script]).arg(runtime).arg(crate::json::to_string_pretty(&given)).output().unwrap();
        let expected = format!("{:?}", ARGS.iter().map(|(_, found)| found.to_vec()).collect::<Vec<_>>());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected, "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn servers_round_trip_and_name_the_variables_they_read() {
        let mut s = McpServer::new("github");
        s.transport = "http".into();
        s.url = "https://example.test/mcp".into();
        s.headers = vec![("Authorization".into(), "Bearer ${GH_TOKEN}".into()), ("X-Org".into(), "$ORG-x".into())];
        s.tools = vec!["search".into()];
        assert_eq!(McpServer::from_json(&s.to_json()), s);
        assert_eq!(s.vars(), vec!["GH_TOKEN".to_string(), "ORG".to_string()]);
        assert!(s.problems().is_empty(), "{:?}", s.problems());
        assert_eq!(s.py(), "{\"transport\": \"http\", \"url\": \"https://example.test/mcp\", \"headers\": {\"Authorization\": \"Bearer ${GH_TOKEN}\", \"X-Org\": \"$ORG-x\"}, \"tools\": [\"search\"]}");
        let mut l = McpServer::new("files");
        l.command = "npx".into();
        l.args = vec!["-y".into(), "@modelcontextprotocol/server-filesystem".into(), ".".into()];
        l.env = vec!["HOME_DIR".into()];
        assert_eq!(McpServer::from_json(&l.to_json()), l);
        assert_eq!(l.py(), "{\"transport\": \"stdio\", \"command\": \"npx\", \"args\": [\"-y\", \"@modelcontextprotocol/server-filesystem\", \".\"], \"env\": [\"HOME_DIR\"], \"tools\": []}");
        let bad = McpServer { name: "my server".into(), transport: "stdio".into(), env: vec!["1X".into()], ..Default::default() };
        assert_eq!(
            bad.problems(),
            vec![
                "MCP server “my server” is not a valid name (letters, digits and _)".to_string(),
                "MCP server “my server”: a stdio server needs a command".into(),
                "MCP server “my server”: “1X” is not an environment variable name".into(),
            ]
        );
        // both project formats keep them, and a workflow without servers writes no key
        let mut g = crate::model::Graph::default();
        let plain = crate::project::to_json(&g, "x", "");
        assert!(!plain.contains("mcp_servers"));
        g.mcp_servers = vec![s.clone(), l.clone()];
        assert_eq!(crate::project::from_json(&crate::project::to_json(&g, "x", "")).unwrap().graph.mcp_servers, g.mcp_servers);
        let files = crate::projectdir::to_files(&g, "x", "").unwrap();
        assert_eq!(crate::projectdir::from_files(&mut |p| Ok(files.get(p).cloned())).unwrap().loaded.graph.mcp_servers, g.mcp_servers);
        assert_eq!(server_of("mcp:github"), Some("github"));
        assert_eq!(server_of("lookup"), None);
    }
}
