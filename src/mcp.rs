//! MCP servers as a tool source (plan item 2.7): a workflow lists servers, an agent enables one with the tool entry
//! `mcp:<server>` and gets every tool the server offers (or the ones the server's `tools` list keeps). The tools are
//! listed when the agent is first built (LangChain's MCP adapters, `langchain-mcp-adapters`) and wrapped so Relay's
//! synchronous nodes can call them (`nodegen::MCP_HELPER`, the same text in `tools/relay_run.py`).
//!
//! Secrets never live here: a stdio server gets the **names** of the variables passed on to it, an HTTP server's
//! header values may name variables (`Bearer $GITHUB_TOKEN`), expanded from the run's environment when it starts.

use crate::json::{obj, string, Value};
use crate::model::is_py_ident;
use crate::nodegen::py_str;

/// The prefix of an agent's tool entry that enables a server: `mcp:github`.
pub const PREFIX: &str = "mcp:";

/// How Relay talks to the server.
pub const TRANSPORTS: &[&str] = &["stdio", "http"];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct McpServer {
    /// What agents use (`mcp:<name>`); a Python name.
    pub name: String,
    /// `stdio` (Relay starts `command args`) or `http` (streamable HTTP at `url`).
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
        out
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
        let list = |v: &[String]| format!("[{}]", v.iter().map(|s| py_str(s.trim())).collect::<Vec<_>>().join(", "));
        let args: Vec<String> = self.args.iter().filter(|a| !a.trim().is_empty()).cloned().collect();
        let env: Vec<String> = self.env.iter().filter(|v| !v.trim().is_empty()).cloned().collect();
        let tools: Vec<String> = self.tools.iter().filter(|v| !v.trim().is_empty()).cloned().collect();
        if self.transport == "http" {
            let headers: Vec<String> = self.headers.iter().map(|(h, v)| format!("{}: {}", py_str(h.trim()), py_str(v))).collect();
            format!("{{\"transport\": \"http\", \"url\": {}, \"headers\": {{{}}}, \"tools\": {}}}", py_str(self.url.trim()), headers.join(", "), list(&tools))
        } else {
            format!("{{\"transport\": \"stdio\", \"command\": {}, \"args\": [{}], \"env\": {}, \"tools\": {}}}", py_str(self.command.trim()), args.iter().map(|a| py_str(a)).collect::<Vec<_>>().join(", "), list(&env), list(&tools))
        }
    }

    pub fn to_json(&self) -> Value {
        let strs = |v: &[String]| Value::Arr(v.iter().map(|s| string(s)).collect());
        let mut e = vec![("name", string(&self.name)), ("transport", string(&self.transport))];
        if self.transport == "http" {
            e.push(("url", string(&self.url)));
            if !self.headers.is_empty() {
                e.push(("headers", Value::Arr(self.headers.iter().map(|(h, v)| obj(vec![("name", string(h)), ("value", string(v))])).collect())));
            }
        } else {
            e.push(("command", string(&self.command)));
            e.push(("args", strs(&self.args)));
            if !self.env.is_empty() {
                e.push(("env", strs(&self.env)));
            }
        }
        if !self.tools.is_empty() {
            e.push(("tools", strs(&self.tools)));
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
        }
    }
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
