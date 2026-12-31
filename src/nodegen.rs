//! Python code for nodes built in Graphelier: node functions, routers, `@tool` functions, the import
//! block and the tiny helpers the generated code relies on.
//!
//! Generated code stays plain LangGraph / LangChain (`create_agent`, `init_chat_model`,
//! `interrupt`, `RetryPolicy`, `InMemorySaver`): Graphelier is not needed to run it.

use std::collections::BTreeSet;

use crate::model::{state_refs, Graph, Kind, Node, ToolDef};

pub fn py_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `s` as the text of a docstring, on one line.
pub fn doc_escape(s: &str) -> String {
    doc_lines(s).replace('\n', " ")
}

/// `s` as the text of a docstring. A quote at the end is escaped too: it would join the three that close the docstring.
pub fn doc_lines(s: &str) -> String {
    let text = s.replace('\\', "\\\\").replace("\"\"\"", "\\\"\\\"\\\"");
    match text.strip_suffix('"') {
        // an odd number of backslashes: this quote is escaped already
        Some(start) if (start.len() - start.trim_end_matches('\\').len()) % 2 == 0 => format!("{start}\\\""),
        _ => text,
    }
}

/// `state.priority == "high"` -> `state["priority"] == "high"`; `state.get(..)` stays the method call it is
pub fn py_expr(expr: &str) -> String {
    let mut out = String::new();
    let mut rest = expr;
    while let Some(i) = rest.find("state.") {
        // only rewrite whole identifiers named `state`
        let boundary_ok = i == 0 || !rest[..i].chars().last().is_some_and(|c| c == '_' || c.is_alphanumeric() || c == '.');
        if !boundary_ok {
            out.push_str(&rest[..i + 6]);
            rest = &rest[i + 6..];
            continue;
        }
        out.push_str(&rest[..i]);
        rest = &rest[i + 6..];
        let key: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if key.is_empty() || crate::model::is_get_call(rest) {
            out.push_str("state.");
        } else {
            out.push_str(&format!("state[\"{key}\"]"));
            rest = &rest[key.len()..];
        }
    }
    out.push_str(rest);
    status_calls(&out)
}

/// `status(..)` in a rule or update expression calls the generated `_status` helper.
fn status_calls(expr: &str) -> String {
    let mut out = String::new();
    let mut rest = expr;
    while let Some(i) = rest.find("status(") {
        let boundary_ok = i == 0 || !rest[..i].chars().last().is_some_and(|c| c == '_' || c.is_alphanumeric() || c == '.');
        out.push_str(&rest[..i]);
        out.push_str(if boundary_ok { "_status(" } else { "status(" });
        rest = &rest[i + 7..];
    }
    out.push_str(rest);
    out
}

/// Indent a code block; an empty block becomes `fallback`.
fn body(code: &str, fallback: &str) -> String {
    let code = code.trim_end();
    let code = if code.trim().is_empty() { fallback } else { code };
    code.lines()
        .map(|l| if l.trim().is_empty() { String::new() } else { format!("    {l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Python expression for a model reference: a string literal, or an environment lookup for
/// `$VAR` / `$VAR|fallback`.
fn model_expr(spec: &str) -> String {
    match crate::env::model_var(spec) {
        Some((var, Some(fallback))) => format!("os.environ.get({}, {})", py_str(var), py_str(fallback)),
        Some((var, None)) => format!("os.environ[{}]", py_str(var)),
        None => py_str(spec.trim()),
    }
}

#[cfg(test)]
fn model_call(model: &str, temperature: Option<f32>, reasoning: &str) -> String {
    model_call_of(&model_expr(model), temperature, reasoning)
}

/// The node's own request options as keyword arguments of `_llm_options` (`max_tokens=800, seed=7`); empty when none is set.
fn own_options(c: &crate::model::NodeCfg) -> String {
    let mut v: Vec<String> = vec![];
    if c.llm_timeout > 0.0 {
        v.push(format!("timeout={}", fmt_f(c.llm_timeout)));
    }
    if let Some(r) = c.llm_max_retries {
        v.push(format!("max_retries={r}"));
    }
    if c.max_tokens > 0 {
        v.push(format!("max_tokens={}", c.max_tokens));
    }
    if let Some(p) = c.top_p {
        v.push(format!("top_p={}", fmt_f(p)));
    }
    if let Some(s) = c.seed {
        v.push(format!("seed={s}"));
    }
    if !c.model_args.trim().is_empty() {
        v.push(format!("extra={}", py_str(c.model_args.trim())));
    }
    v.join(", ")
}

/// The node's tool settings as arguments of `_tool_options` / `_bind_tools`.
fn tool_settings(c: &crate::model::NodeCfg) -> String {
    let parallel = match c.parallel_tool_calls {
        Some(true) => "True",
        Some(false) => "False",
        None => "None",
    };
    format!("{}, {parallel}", py_str(c.tool_choice.trim()))
}

/// `init_chat_model(..)` of a node with all its model settings (temperature, reasoning, `own_options`).
fn node_model_call(name: &str, c: &crate::model::NodeCfg) -> String {
    model_call_with(name, c.temperature, &c.reasoning, &own_options(c))
}

/// `init_chat_model(<name>, ..)` for a Python expression `name` (a fallback model is passed in by name).
#[cfg(test)]
fn model_call_of(name: &str, temperature: Option<f32>, reasoning: &str) -> String {
    model_call_with(name, temperature, reasoning, "")
}

/// `own`: the node's own request options as keyword arguments (`own_options`), passed to `_llm_options` where they win.
fn model_call_with(name: &str, temperature: Option<f32>, reasoning: &str, own: &str) -> String {
    // `**_llm_options(..)`: request options from LLM_TIMEOUT / LLM_MAX_RETRIES / LLM_MAX_TOKENS / LLM_TOP_P / LLM_SEED /
    // LLM_REASONING_EFFORT (nothing when unset); the node's own reasoning effort and options are passed in and win.
    let args: Vec<String> = [if reasoning.is_empty() { String::new() } else { py_str(reasoning) }, own.to_string()].into_iter().filter(|a| !a.is_empty()).collect();
    let opts = format!("**_llm_options({})", args.join(", "));
    match temperature {
        Some(t) => format!("init_chat_model({name}, temperature={}, {opts})", fmt_f(t)),
        None => format!("init_chat_model({name}, {opts})"),
    }
}

/// The model of an LLM router. Temperature: the node's own, else `LLM_ROUTER_TEMPERATURE`, else none (the provider's
/// default; some models reject an explicit temperature). It used to be a fixed 0.
#[cfg(test)]
fn router_model_call(model: &str, temperature: Option<f32>, reasoning: &str) -> String {
    router_call(model_call(model, temperature, reasoning), temperature)
}

/// An LLM router's model with all the node's settings.
fn router_node_model_call(c: &crate::model::NodeCfg) -> String {
    router_call(node_model_call(&model_expr(&c.router_model), c), c.temperature)
}

fn router_call(call: String, temperature: Option<f32>) -> String {
    match (temperature, call.strip_suffix(')')) {
        (None, Some(head)) => format!("{head}, **_env_temperature({}))", py_str(ROUTER_TEMPERATURE_VAR)),
        _ => call,
    }
}

/// The environment variable an LLM router's temperature comes from when the node sets none.
pub const ROUTER_TEMPERATURE_VAR: &str = "LLM_ROUTER_TEMPERATURE";

fn fmt_f(t: f32) -> String {
    let s = format!("{t:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// A map router's body (`return _send_each(state, "docs", "doc", ["worker"]) or "default"`): one `Send` per item and
/// destination, the item under its key next to the rest of the state. Same text in `tools/graphelier_run.py` (a `runtime` test).
pub const SEND_EACH_HELPER: &str = r#"def _send_each(state, key, item_key, nodes, payload=None):
    """One Send per item of state[key] and node (a "for each item" router). The node receives payload(state, item),
    else the state with the item under item_key."""
    items = state.get(key)
    if items is None:
        return []
    if isinstance(items, (str, bytes, dict)) or not hasattr(items, "__iter__"):
        raise TypeError(f"{key} must be a list to run a node once per item, got {type(items).__name__}")
    return [Send(node, payload(state, item) if payload else {**state, item_key: item}) for item in items for node in nodes]
"#;

/// A "for each item" router: `_send_each(..)` for the first branch's nodes, else the default branch's name.
pub fn map_router_def(name: &str, state: &str, n: &Node, nodes: &[String]) -> String {
    let list = nodes.iter().map(|t| py_str(t)).collect::<Vec<_>>().join(", ");
    let payload = match n.cfg.map_payload.trim() {
        "" => String::new(),
        expr => format!(", lambda state, item: {}", py_expr(expr)),
    };
    format!(
        "def {name}(state: {state}):\n    \"\"\"{}\"\"\"\n    return _send_each(state, {}, {}, [{list}]{payload}) or {}\n",
        doc_escape(&n.name),
        py_str(n.cfg.map_over.trim()),
        py_str(n.cfg.map_as.trim()),
        py_str(n.rules.last().map_or("default", |r| r.name.as_str())),
    )
}

/// The router function of `n` in `g`: `map_router_def` for a "for each item" router (it needs the destinations), else
/// `router_def`.
pub fn router_def_in(g: &crate::model::Graph, name: &str, state: &str, n: &Node) -> String {
    if n.cfg.llm_router && !n.rules.is_empty() && !n.cfg.router_send.trim().is_empty() {
        // the router sends the work itself, so it needs each branch's nodes
        let branches: Vec<String> = n
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let nodes: Vec<String> = g.targets(n.id, i).iter().filter_map(|t| g.node(*t)).filter(|t| t.kind != Kind::End).map(|t| py_str(&t.ident)).collect();
                format!("{}: [{}]", py_str(&r.name), nodes.join(", "))
            })
            .collect();
        return llm_router_def(name, state, n, &format!("(state, {}, {{{}}})", py_str(n.cfg.router_send.trim()), branches.join(", ")));
    }
    if n.maps() {
        let nodes: Vec<String> = g.targets(n.id, 0).iter().filter_map(|t| g.node(*t)).map(|t| t.ident.clone()).collect();
        return map_router_def(name, state, n, &nodes);
    }
    router_def(name, state, n)
}

/// A handoff tool of an agent (`NodeCfg::handoffs`): `transfer_to_<node>(task)` ends the agent and continues the run at
/// `node`, with the task in state key `key` (`Command(goto=node, graph=Command.PARENT)`: the command is for the workflow,
/// not for the agent's own loop). Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const HANDOFF_HELPER: &str = r#"def _handoff(node, key):
    """The tool `transfer_to_<node>`: ends this agent and continues the run at `node`, the task in state key `key`."""
    from langchain_core.tools import tool
    from langgraph.types import Command

    @tool(f"transfer_to_{node}", description=f"Hand the work over to {node}: say in `task` what it should do. You stop here; {node} continues.")
    def transfer(task: str):
        return Command(goto=node, graph=Command.PARENT, update={key: task} if key else {})

    return transfer
"#;

/// `goto=` of a routing Update-state node's branch: one node, or a list when the branch has several.
fn goto(targets: &[String]) -> String {
    match targets {
        [one] => py_str(one),
        many => format!("[{}]", many.iter().map(|t| py_str(t)).collect::<Vec<_>>().join(", ")),
    }
}

/// The function of a node in `g`: a routing Update-state node (`Node::commands`) returns `Command(update=.., goto=..)`
/// per branch (it needs its destinations), anything else is `node_def`.
pub fn node_def_in(g: &crate::model::Graph, n: &Node, state: &str) -> String {
    if n.kind == Kind::Subgraph {
        return subgraph_def(g, n, state);
    }
    if n.code_routes() {
        let mut to: Vec<String> = vec![];
        for t in g.targets(n.id, 0).iter().filter_map(|t| g.node(*t)) {
            let t = py_str(if t.kind == Kind::End { "__end__" } else { &t.ident });
            if !to.contains(&t) {
                to.push(t);
            }
        }
        let plain = node_def_with(n, state, false, &g.mcp_servers, None, ("", ""), Trim::Whole, &[]);
        return if to.is_empty() { plain } else { plain.replacen("-> dict:", &format!("-> Command[Literal[{}]]:", to.join(", ")), 1) };
    }
    if !n.commands() {
        // a sub-agent reads the state its caller sees, so the caller provides it too
        let sees = n.kind == Kind::Agent && (n.cfg.tools.iter().any(|t| g.find_tool(t).is_some_and(|t| t.reads_state)) || n.cfg.subagents.iter().any(|s| !s.trim().is_empty()));
        // by id: an exporter may have renamed `n` to a free function name
        let asked = g.node(n.id).filter(|o| g.is_asked(o)).map(|o| if g.is_helper(o) { Asked::Only } else { Asked::AlsoNode });
        let writes = g.tool_write_keys(n);
        let sees = sees || (n.kind == Kind::Agent && !writes.is_empty());
        return node_def_with(n, state, sees, &g.mcp_servers, asked, (&g.settings.shared_prompt_file, &g.settings.shared_prompt), Trim::of(g, n.id), &writes);
    }
    let dest = |t: &crate::model::NodeId| g.node(*t).map(|d| if d.kind == Kind::End { "__end__".to_string() } else { d.ident.clone() });
    let per_port: Vec<Vec<String>> = (0..n.rules.len()).map(|i| g.targets(n.id, i).iter().filter_map(dest).collect()).collect();
    let mut all: Vec<String> = vec![];
    for t in per_port.iter().flatten() {
        if !all.contains(t) {
            all.push(t.clone());
        }
    }
    let literal = all.iter().map(|t| py_str(t)).collect::<Vec<_>>().join(", ");
    let mut s = format!(
        "def {}(state: {state}) -> Command[Literal[{literal}]]:\n    \"\"\"{} ({})\"\"\"\n    update = {}\n",
        n.ident,
        doc_escape(&n.name),
        n.kind.label(),
        update_dict(&n.cfg)
    );
    let last = n.rules.len() - 1;
    for (i, r) in n.rules.iter().enumerate() {
        let ret = format!("return Command(update=update, goto={})", goto(&per_port[i]));
        match &r.expr {
            Some(e) if i != last => s.push_str(&format!("    if {}:\n        {ret}\n", py_expr(e))),
            _ => s.push_str(&format!("    {ret}\n")),
        }
    }
    s
}

/// `{"key": expr, ...}` of an Update-state node (an empty value sets None).
fn update_dict(c: &crate::model::NodeCfg) -> String {
    let items: Vec<String> = c
        .updates
        .iter()
        .filter(|(k, _)| !k.trim().is_empty())
        .map(|(k, e)| format!("{}: {}", py_str(k.trim()), if e.trim().is_empty() { "None".into() } else { py_expr(e) }))
        .collect();
    format!("{{{}}}", items.join(", "))
}

/// A router function. Rule mode: `if cond: return "rule"` for each rule, the last unconditional.
/// LLM mode: a model reads the route names and descriptions and picks one.
pub fn router_def(name: &str, state: &str, n: &Node) -> String {
    if n.cfg.llm_router && !n.rules.is_empty() {
        return llm_router_def(name, state, n, "");
    }
    rule_router_def(name, state, n, py_expr)
}

/// A rule router over a state that is an object: `state.priority` is Python as it stands.
pub fn attribute_router_def(name: &str, state: &str, n: &Node) -> String {
    rule_router_def(name, state, n, status_calls)
}

fn rule_router_def(name: &str, state: &str, n: &Node, python: fn(&str) -> String) -> String {
    let mut s = format!("def {name}(state: {state}) -> str:\n    \"\"\"{}\"\"\"\n", doc_escape(&n.name));
    let last = n.rules.len().saturating_sub(1);
    for (i, r) in n.rules.iter().enumerate() {
        match &r.expr {
            Some(e) if i != last => s.push_str(&format!("    if {}:\n        return {}\n", python(e), py_str(&r.name))),
            _ => s.push_str(&format!("    return {}\n", py_str(&r.name))),
        }
    }
    if n.rules.is_empty() {
        s.push_str("    return \"\"\n");
    }
    s
}

fn llm_router_def(name: &str, state: &str, n: &Node, send: &str) -> String {
    let c = &n.cfg;
    let routes: Vec<String> = n
        .rules
        .iter()
        .map(|r| format!("({}, {})", py_str(&r.name), py_str(r.expr.as_deref().unwrap_or("anything else"))))
        .collect();
    let cache = format!("_{name}_llm");
    let mut extra = String::new();
    if !c.router_instruction.trim().is_empty() {
        extra.push_str(&format!(", instruction={}", py_str(c.router_instruction.trim())));
    }
    if c.router_structured {
        extra.push_str(", structured=True");
    }
    if !send.is_empty() {
        extra.push_str(&format!(", send={send}"));
    } else if c.router_multi {
        extra.push_str(", several=True");
    }
    let returns = if !send.is_empty() || c.router_multi { "list" } else { "str" };
    format!(
        "@lru_cache(maxsize=None)\n\
         def {cache}():\n    return {model}\n\n\n\
         def {name}(state: {state}) -> {returns}:\n    \"\"\"{doc}\"\"\"\n    \
         routes = [{routes}]\n    \
         return _ask_route({cache}(), _fmt({prompt}, state), routes, {router}{extra})\n",
        model = router_node_model_call(c),
        router = py_str(name),
        doc = doc_escape(&n.name),
        routes = routes.join(", "),
        prompt = py_str(&c.router_prompt),
    )
}

/// The function for a non-router node.
#[cfg(test)]
pub fn node_def(n: &Node, state: &str) -> String {
    node_def_with(n, state, false, &[], None, ("", ""), Trim::Whole, &[])
}

/// How other agents use an agent: as a tool besides its node, or only as a tool (no node function).
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    AlsoNode,
    Only,
}

/// State keys as a Python tuple.
fn key_tuple(keys: &[String]) -> String {
    format!("({},)", keys.iter().map(|k| py_str(k)).collect::<Vec<_>>().join(", "))
}

/// `tools_see_state`: one of the agent's tools reads the workflow state, so the agent runs inside `_tools_see(state)`.
/// `mcp`: the workflow's MCP servers, for the agent's `mcp:<server>` entries.
/// The names of the tools that ask first, as a Python list, or "". An MCP server there stands for all its tools,
/// whose names are only known when it is asked.
fn approval_names(c: &crate::model::NodeCfg, mcp: &[crate::mcp::McpServer]) -> String {
    let asked = || c.approve_tools.iter().map(|t| t.trim()).filter(|t| !t.is_empty());
    let named: Vec<String> = asked().filter(|t| crate::mcp::server_of(t).is_none()).map(py_str).collect();
    let mut parts: Vec<String> = if named.is_empty() { vec![] } else { vec![format!("[{}]", named.join(", "))] };
    parts.extend(asked().filter_map(crate::mcp::server_of).filter_map(|s| mcp.iter().find(|m| m.name == s)).map(|m| format!("[t.name for t in _mcp_tools({}, {})]", py_str(&m.name), m.py())));
    parts.join(" + ")
}

/// `[a, b] + _mcp_tools("server", {..})`: the named tools, then those of the node's MCP servers; empty when none.
fn tools_list(c: &crate::model::NodeCfg, listed: &[String], mcp: &[crate::mcp::McpServer]) -> String {
    let mut parts = if listed.is_empty() { vec![] } else { vec![format!("[{}]", listed.join(", "))] };
    parts.extend(c.tools.iter().filter_map(|t| crate::mcp::server_of(t)).filter_map(|s| mcp.iter().find(|m| m.name == s)).map(|m| format!("_mcp_tools({}, {})", py_str(&m.name), m.py())));
    parts.join(" + ")
}

/// The node's guardrails as an expression (empty lists when neither the node nor the environment names any).
/// How a node trims the shared history.
#[derive(Clone, Copy, PartialEq)]
enum Trim {
    /// It is the only writer: the list is replaced.
    Whole,
    /// It writes beside another node: only the messages that fall off are removed.
    ById,
    /// Beside another node where single messages cannot be removed.
    Never,
}

impl Trim {
    fn of(g: &Graph, id: crate::model::NodeId) -> Trim {
        match (g.writes_history_beside(id), g.trims_beside_by_id()) {
            (false, _) => Trim::Whole,
            (true, true) => Trim::ById,
            (true, false) => Trim::Never,
        }
    }
}

/// The argument of a node's token limit on the history; empty when unset, so the default stays the helper's own.
fn token_limit(c: &crate::model::NodeCfg) -> String {
    match c.keep_history_tokens {
        0 => String::new(),
        n => format!(", {n}"),
    }
}

fn guardrails_call(c: &crate::model::NodeCfg) -> String {
    let types = c.pii_types.iter().map(|t| py_str(t.trim())).collect::<Vec<_>>().join(", ");
    format!("_guardrails([{types}], {}, {})", py_str(c.pii_strategy.trim()), py_str(&c.block_pattern))
}

/// The node's own system prompt as an expression.
fn own_system(c: &crate::model::NodeCfg) -> String {
    if c.system_prompt.trim().is_empty() {
        "\"\"".to_string()
    } else {
        format!("_fmt({}, state)", py_str(&c.system_prompt))
    }
}

/// The workflow's file and typed instructions, as the arguments after the node's own prompt.
fn shared_args((file, text): (&str, &str)) -> String {
    match (file.trim(), text.trim()) {
        ("", "") => String::new(),
        (file, "") => format!(", {}", py_str(file)),
        (file, _) => format!(", {}, {}", py_str(file), py_str(text)),
    }
}

/// The system message entry of an agent's message list. With shared instructions it is always there, because
/// `LLM_SHARED_PROMPT_FILE` may name a file at run time.
fn system_message(c: &crate::model::NodeCfg, shared: (&str, &str)) -> Option<String> {
    if c.shared_prompt {
        Some(format!("*_system_messages({}{})", own_system(c), shared_args(shared)))
    } else {
        (!c.system_prompt.trim().is_empty()).then(|| format!("SystemMessage({})", own_system(c)))
    }
}

#[allow(clippy::too_many_arguments)]
fn node_def_with(n: &Node, state: &str, tools_see_state: bool, mcp: &[crate::mcp::McpServer], asked: Option<Asked>, shared: (&str, &str), history: Trim, writes: &[String]) -> String {
    let c = &n.cfg;
    let asy = if n.kind == Kind::Tool && c.code_async { "async " } else { "" };
    let head = format!("{asy}def {}(state: {state}) -> dict:\n    \"\"\"{} ({})\"\"\"\n", n.ident, doc_escape(&n.name), n.kind.label());
    match n.kind {
        Kind::Agent => {
            let mut listed: Vec<String> = c.tools.iter().filter(|t| crate::mcp::server_of(t).is_none()).cloned().collect();
            for h in c.handoffs.iter().map(|h| h.trim()).filter(|h| !h.is_empty()) {
                listed.push(format!("_handoff({}, {})", py_str(h), py_str(c.output_key.trim())));
            }
            listed.extend(c.subagents.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).map(|s| format!("ask_{s}")));
            let tools = tools_list(c, &listed, mcp);
            let options = if tools.is_empty() { String::new() } else { format!(" + _tool_options({})", tool_settings(c)) };
            let tools = if tools.is_empty() { tools } else { format!("        tools={tools},\n") };
            let runner = format!("_{}_agent", n.ident);
            // middleware, in order: summarising (rewrites the conversation), model fallback, clearing of old tool
            // results (per call), approval of tool calls (after the model asked for them)
            let fallbacks: Vec<String> = c.fallback_models.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).map(model_expr).collect();
            let ask = approval_names(c, mcp);
            let approval = if ask.is_empty() { String::new() } else { format!(" + _tool_approval({ask})") };
            let guards = guardrails_call(c);
            let middleware = format!(
                "        middleware={guards}\n        + _summarization(lambda: {}, {}, {})\n        + _model_fallback(lambda name: {}, [{}])\n        + _stream_retry()\n        + _context_edits({}, {})\n        + _call_limits({}, {}){options}{approval},\n",
                node_model_call(&model_expr(&c.model), c),
                c.summarize_after,
                c.summarize_keep,
                node_model_call("name", c),
                fallbacks.join(", "),
                c.keep_tool_results,
                c.clear_after,
                c.max_model_calls,
                c.max_tool_calls
            );
            let fields: Vec<String> = c
                .answer_fields
                .iter()
                .map(|(f, t, d)| format!("({}, {}, {})", py_str(f.trim()), py_str(t.trim()), py_str(d.trim())))
                .collect();
            let middleware = if fields.is_empty() {
                middleware
            } else {
                format!("{middleware}        response_format=_answer_format({}, [{}]),\n", py_str(&format!("{}_answer", n.ident)), fields.join(", "))
            };
            let mut s = format!(
                "@lru_cache(maxsize=None)\ndef {runner}():\n    return create_agent(\n        {},\n{tools}{middleware}    )\n\n\n",
                node_model_call(&model_expr(&c.model), c)
            );
            let factory_len = s.len();
            s.push_str(&head);
            let prompt_line = format!("    prompt = _fmt({}, state)\n", py_str(&c.prompt));
            s.push_str(&prompt_line);
            let mentioned: Vec<String> = [&c.prompt, &c.system_prompt].iter().flat_map(|t| state_refs(t)).collect();
            let sections: Vec<String> = c
                .context_keys
                .iter()
                .map(|k| k.trim())
                .filter(|k| !k.is_empty() && !mentioned.iter().any(|m| m == k))
                .map(|k| format!("({}, {})", py_str(&context_label(k, k == c.output_key.trim())), py_str(k)))
                .collect();
            if !sections.is_empty() {
                s.push_str(&format!("    prompt += _sections(state, [{}])\n", sections.join(", ")));
            }
            let ask = asked.map(|_| {
                let name = format!("ask_{}", n.ident);
                let mut t = format!(
                    "@tool({}, description={})\ndef {name}(task: str) -> str:\n    state = _state()\n{prompt_line}",
                    py_str(&name),
                    py_str(c.ask_description.trim())
                );
                if !sections.is_empty() {
                    t.push_str(&format!("    prompt += _sections(state, [{}])\n", sections.join(", ")));
                }
                t.push_str("    prompt += \"\\n\\n## Task\\n\" + task\n");
                let system = system_message(c, shared).map(|m| format!("{m}, ")).unwrap_or_default();
                t.push_str(&format!("    result = {runner}().invoke({{\"messages\": [{system}HumanMessage(prompt)]}})\n"));
                if c.answer_fields.is_empty() {
                    t.push_str("    return _text(result[\"messages\"][-1].content)\n");
                } else {
                    t.push_str("    return json.dumps(result[\"structured_response\"], ensure_ascii=False)\n");
                }
                // lets a tracer nest what the sub-agent does under the call
                t.push_str(&format!("\n\n{name}.metadata = {{\"graphelier_agent\": {}}}\n", py_str(&n.ident)));
                t
            });
            if asked == Some(Asked::Only) {
                s.truncate(factory_len);
                s.push_str(ask.as_deref().unwrap_or_default());
                return s;
            }
            let mut msgs: Vec<String> = vec![];
            msgs.extend(system_message(c, shared));
            if c.use_history {
                msgs.push("*state.get(\"messages\", [])".into());
            }
            let conversation = py_str(&crate::model::conversation_key(&n.ident));
            if c.resume {
                msgs.push(format!("*(state.get({conversation}) or [])"));
            }
            msgs.push("HumanMessage(prompt)".into());
            let call = format!("result = {runner}().invoke({{\"messages\": [{}]}})", msgs.join(", "));
            if !writes.is_empty() {
                s.push_str(&format!("    with _tools_see(state, {}) as written:\n        {call}\n", key_tuple(writes)));
            } else if tools_see_state {
                s.push_str(&format!("    with _tools_see(state):\n        {call}\n"));
            } else {
                s.push_str(&format!("    {call}\n"));
            }
            // what goes into the state passes the guardrails too; the model's messages already have
            if c.answer_fields.is_empty() {
                s.push_str("    reply = _text(result[\"messages\"][-1].content)\n");
            } else {
                s.push_str(&format!("    reply = _guard_value(result[\"structured_response\"], {guards})\n"));
            }
            let key = py_str(&c.output_key);
            let mut own = if c.resume { format!(", {conversation}: [m for m in result[\"messages\"] if m.type != \"system\"]") } else { String::new() };
            if !writes.is_empty() {
                own.push_str(", **written");
            }
            if c.use_history {
                let said = if c.answer_fields.is_empty() { "reply" } else { "json.dumps(reply, ensure_ascii=False)" };
                let said = format!("[*_guard([HumanMessage(prompt)], {guards}), AIMessage({said})]");
                // trimming replaces the whole list, which would lose what a node running beside this one adds
                let update = match history {
                    Trim::Whole => format!("_trim_history(state, {said}, {}{})", c.keep_history, token_limit(c)),
                    Trim::ById => format!("_trim_history(state, {said}, {}{}, beside=True)", c.keep_history, token_limit(c)),
                    Trim::Never => said,
                };
                s.push_str(&format!("    return {{{key}: reply, \"messages\": {update}{own}}}\n"));
            } else {
                s.push_str(&format!("    return {{{key}: reply{own}}}\n"));
            }
            if let Some(ask) = ask {
                s.push_str("\n\n");
                s.push_str(&ask);
            }
            s
        }
        Kind::Model => {
            let tools = tools_list(c, &c.tools.iter().filter(|t| crate::mcp::server_of(t).is_none()).cloned().collect::<Vec<_>>(), mcp);
            let bound = |model: String| if tools.is_empty() { model } else { format!("_bind_tools({model}, {tools}, {})", tool_settings(c)) };
            let runner = format!("_{}_llm", n.ident);
            let own = own_system(c);
            let system = if c.shared_prompt { format!("_with_shared({own}{})", shared_args(shared)) } else { own };
            let prompt = if c.prompt.trim().is_empty() { "\"\"".to_string() } else { format!("_fmt({}, state)", py_str(&c.prompt)) };
            let model = node_model_call(&model_expr(&c.model), c);
            let fallbacks: Vec<String> = c.fallback_models.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).map(model_expr).collect();
            // summarising rewrites the history, so never beside another writer; trimming there removes single messages
            // (see `Graph::trims_beside_by_id`)
            let (summary_fn, summary) = if history != Trim::Whole {
                (String::new(), "[]".to_string())
            } else {
                let name = format!("_{}_summary", n.ident);
                (format!("@lru_cache(maxsize=None)\ndef {name}():\n    return _summarization(lambda: {model}, {}, {})\n\n\n", c.summarize_after, c.summarize_keep), format!("{name}()"))
            };
            format!(
                "@lru_cache(maxsize=None)\ndef {runner}():\n    return _with_model_fallbacks({}, lambda name: {}, [{}])\n\n\n{summary_fn}{head}    return _model_step(state, {runner}(), {system}, {prompt}, {}, {}, {}, {}, {summary}{})\n",
                bound(model.clone()),
                bound(node_model_call("name", c)),
                fallbacks.join(", "),
                py_str(c.output_key.trim()),
                guardrails_call(c),
                if history == Trim::Never { -1 } else { i64::from(c.keep_history) },
                c.max_model_calls,
                match history {
                    Trim::Whole => token_limit(c),
                    Trim::ById => format!("{}, beside=True", token_limit(c)),
                    Trim::Never => String::new(),
                }
            )
        }
        Kind::ToolNode => {
            let tools = tools_list(c, &c.tools.iter().filter(|t| crate::mcp::server_of(t).is_none()).cloned().collect::<Vec<_>>(), mcp);
            let tools = if tools.is_empty() { "[]".to_string() } else { tools };
            let ask = approval_names(c, mcp);
            let ask = if ask.is_empty() { "[]".to_string() } else { ask };
            let writes = if writes.is_empty() { String::new() } else { format!(", writes={}", key_tuple(writes)) };
            format!("{} = _loop_tools(ToolNode({tools}), {ask}, {}{writes})\n", n.ident, c.max_tool_calls)
        }
        Kind::Tool => format!("{head}{}\n", body(&c.code, "return {}")),
        Kind::UpdateState => format!("{head}    return {}\n", update_dict(c)),
        Kind::Human => format!(
            "{head}    answer = interrupt(_fmt({}, state))\n    return {{{}: answer}}\n",
            py_str(&c.question),
            py_str(&c.answer_key)
        ),
        // Merge (and anything else without behaviour of its own) just passes through.
        _ => format!("{head}    return {{}}\n"),
    }
}

/// Retry-on exception names and the "on failure, go on at" handler (`NodeCfg::retry_on`, `on_error`). Same text in
/// `tools/graphelier_run.py` (a `runtime` test compares them).
pub const RELIABILITY_HELPER: &str = r#"def _exceptions(names):
    """The exception classes a retry policy retries on, by name: built-in (`ValueError`) or `module.Class`."""
    import builtins
    import importlib

    found = []
    for name in names:
        module, _, cls = name.rpartition(".")
        try:
            e = getattr(importlib.import_module(module), cls, None) if module else getattr(builtins, name, None)
        except ImportError:
            e = None
        if not (isinstance(e, type) and issubclass(e, BaseException)):
            raise ValueError(f"retry on: “{name}” is not an exception class that can be imported")
        found.append(e)
    return tuple(found)


def _on_error(key, target):
    """A node's error handler: writes "<node>: <ErrorType>: <message>" into the state key and goes on at `target`."""
    from langgraph.errors import NodeError
    from langgraph.types import Command

    def handler(state, error: NodeError):
        return Command(update={key: f"{error.node}: {type(error.error).__name__}: {error.error}"}, goto=target)

    return handler
"#;

/// The synchronous entry of an async tool (`ToolDef::is_async`). Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const SYNC_ALSO_HELPER: &str = r#"def _sync_also(t):
    """Lets an async tool (`async def`) run in a synchronous agent too: a call without a running event loop runs the
    coroutine to its end there, a call from inside one runs it in a worker thread."""
    import asyncio
    import concurrent.futures

    def call(**kwargs):
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            return asyncio.run(t.coroutine(**kwargs))
        with concurrent.futures.ThreadPoolExecutor(1) as pool:
            return pool.submit(asyncio.run, t.coroutine(**kwargs)).result()

    t.func = call
    return t
"#;

/// Async node code and node timeouts in a synchronous graph (`NodeCfg::code_async`, `timeout`). Same text in
/// `tools/graphelier_run.py` (a `runtime` test compares them).
pub const BOUNDED_HELPER: &str = r#"def _bounded(fn, seconds=0.0):
    """A node function that LangGraph can run synchronously: an `async def` one runs its coroutine to the end, and
    with `seconds` a call gives up after that many seconds with TimeoutError (retries and "on failure" then apply).
    Async code is cancelled; synchronous code cannot be stopped, so it finishes in a background thread, unused."""
    import asyncio
    import contextvars
    import functools
    import inspect
    import threading

    def late():
        return TimeoutError(f"node {fn.__name__} took longer than {seconds:g} s")

    if inspect.iscoroutinefunction(fn):

        @functools.wraps(fn)
        def node(state):
            try:
                return asyncio.run(asyncio.wait_for(fn(state), seconds) if seconds else fn(state))
            except asyncio.TimeoutError:
                raise late() from None

        return node
    if not seconds:
        return fn

    @functools.wraps(fn)
    def node(state):
        box, ctx = {}, contextvars.copy_context()

        def work():
            try:
                box["value"] = ctx.run(fn, state)
            except BaseException as e:  # noqa: BLE001 - raised again in the caller
                box["error"] = e

        # a daemon thread: an abandoned call never keeps the process alive at exit
        t = threading.Thread(target=work, daemon=True)
        t.start()
        t.join(seconds)
        if t.is_alive():
            raise late()
        if "error" in box:
            raise box["error"]
        return box["value"]

    return node
"#;

/// Runs a subgraph as one step (`Kind::Subgraph`). Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const SUBGRAPH_HELPER: &str = r#"def _subgraph_call(graph, state, inputs, outputs, start):
    """Runs a subgraph as one step: its input is `start` (its own initial values) with `inputs` [(its key, this
    workflow's key)] filled from the state; returns `outputs` [(this workflow's key, its key)] from its final state."""
    steps = [name for name in graph.nodes if name != "__start__"]  # the run log shows these under this node
    result = graph.invoke({**start, **{key: state[here] for key, here in inputs if here in state}}, {"metadata": {"graphelier_steps": steps}})
    return {here: result[key] for here, key in outputs if key in result}
"#;

/// A subgraph's generated module, run from its source text kept in the parent module (so that stays one file). It knows that
/// file, which `_cache_key` reads. (Called `_subgraph_module` before it did: a file exported then keeps the old one.)
const SUBGRAPH_MODULE_HELPER: &str = r#"def _embedded_module(name, source):
    """A subgraph's generated module, run from its source text (kept in this file so it stays standalone)."""
    import types

    module = types.ModuleType(f"graphelier_subgraph_{name}")
    module.__file__ = globals().get("__file__", "")
    exec(compile(source, f"<subgraph {name}>", "exec"), module.__dict__)
    return module
"#;

thread_local! {
    /// The project folders being generated, outermost first (a subgraph that leads back to one of them is a cycle).
    static SUBGRAPH_STACK: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(vec![]) };
    /// Generated child modules by folder, with a fingerprint of the folder's files (the code preview asks every frame).
    static SUBGRAPH_CACHE: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, (u64, Subgraph)>> = std::cell::RefCell::new(Default::default());
}

/// What a subgraph node needs from the project it runs.
#[derive(Clone)]
pub struct Subgraph {
    pub name: String,
    pub module: String,
    pub fields: Vec<(String, String)>,
    pub start: String,
    /// It has nodes that cache their results.
    pub cached: bool,
}

/// Sizes and modification times of the files of a project folder (not `.relay`, `runner`, `.git`).
fn fingerprint(dir: &std::path::Path) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    if let Ok(m) = std::fs::metadata(dir) {
        if m.is_file() {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            return h ^ m.len().wrapping_mul(0x0100_0000_01b3) ^ t;
        }
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name();
            if [".relay", ".graphelier", "runner", ".git"].iter().any(|x| name == *x) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
                continue;
            }
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            for v in [m.len(), t] {
                h ^= v;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            for b in e.path().to_string_lossy().bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    h
}

/// Reads the workflow of a project folder or of a single `.graphelier.json` file.
pub fn read_subgraph(target: &std::path::Path) -> Result<(crate::model::Graph, String), String> {
    if target.is_file() {
        let text = crate::safefs::read_text(target).map_err(|e| e.to_string())?;
        let mut loaded = crate::project::from_json(&text)?;
        loaded.graph.base_dir = target.parent().map(std::path::Path::to_path_buf);
        return Ok((loaded.graph, loaded.name));
    }
    let opened = crate::projectdir::read_dir(target)?;
    Ok((opened.loaded.graph, opened.loaded.name))
}

/// The project a subgraph node runs, generated as a module, or why it cannot be (the texts the runtime uses).
pub fn subgraph_of(g: &crate::model::Graph, n: &Node) -> Result<Subgraph, String> {
    let rel = n.cfg.subgraph.trim();
    let missing = || format!("{}: the subgraph project “{rel}” does not exist", n.name);
    let manifest = crate::model::subgraph_manifest(g.base_dir.as_deref(), rel).ok_or_else(missing)?;
    // a folder is known by its path, a single file by its own (so two files of one folder are not a cycle)
    let folder = crate::brand::is_manifest(&manifest);
    let target = if folder { manifest.parent().ok_or_else(missing)? } else { manifest.as_path() };
    let canon = target.canonicalize().map_err(|_| missing())?;
    let own = g.base_dir.as_ref().and_then(|b| b.canonicalize().ok());
    if own.as_ref() == Some(&canon) || SUBGRAPH_STACK.with(|s| s.borrow().contains(&canon)) {
        return Err(format!("{}: the subgraph project “{rel}” runs this workflow again (a cycle)", n.name));
    }
    let print = fingerprint(&canon);
    if let Some((p, s)) = SUBGRAPH_CACHE.with(|c| c.borrow().get(&canon).cloned()) {
        if p == print && SUBGRAPH_STACK.with(|s| s.borrow().is_empty()) {
            return Ok(s);
        }
    }
    let (child, name) = read_subgraph(&canon).map_err(|e| format!("{}: the subgraph project “{rel}” does not load: {e}", n.name))?;
    SUBGRAPH_STACK.with(|s| s.borrow_mut().extend(own.clone().into_iter().chain([canon.clone()])));
    let module = crate::export::langgraph_python(&child, &name);
    SUBGRAPH_STACK.with(|s| {
        let mut s = s.borrow_mut();
        let keep = s.len() - 1 - usize::from(own.is_some());
        s.truncate(keep);
    });
    let out = Subgraph { name, module, fields: child.all_state_fields(), start: child.default_input_json(), cached: crate::export::uses_cache(&child) };
    SUBGRAPH_CACHE.with(|c| c.borrow_mut().insert(canon, (print, out.clone())));
    Ok(out)
}

/// State key pairs of a subgraph node: (subgraph key, this workflow's key) in, (this workflow's key, subgraph key) out.
pub type KeyPairs = Vec<(String, String)>;

/// The key pairs a subgraph node passes in and takes back: the node's own, else every key both workflows have (in the
/// subgraph's field order). `graphelier_run.subgraph_keys` is the same rule.
pub fn subgraph_keys(n: &Node, parent: &[(String, String)], child: &[(String, String)]) -> (KeyPairs, KeyPairs) {
    let trimmed = |v: &[(String, String)]| -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.trim().to_string(), b.trim().to_string())).filter(|(a, b)| !a.is_empty() && !b.is_empty()).collect()
    };
    let shared: Vec<String> = child.iter().map(|(k, _)| k.clone()).filter(|k| parent.iter().any(|(p, _)| p == k)).collect();
    let ins = trimmed(&n.cfg.subgraph_inputs);
    let outs = trimmed(&n.cfg.subgraph_outputs);
    let ins = if ins.is_empty() && n.cfg.subgraph_inputs.is_empty() { shared.iter().map(|k| (k.clone(), k.clone())).collect() } else { ins };
    let outs = if outs.is_empty() && n.cfg.subgraph_outputs.is_empty() { shared.iter().map(|k| (k.clone(), k.clone())).collect() } else { outs };
    (ins, outs)
}

/// The definitions of a subgraph node: the child module as a string, its graph (compiled without a checkpointer of its
/// own, so it uses this run's) and the node function.
pub fn subgraph_def(g: &crate::model::Graph, n: &Node, state: &str) -> String {
    let head = format!("def {}(state: {state}) -> dict:\n    \"\"\"{} ({})\"\"\"\n", n.ident, doc_escape(&n.name), n.kind.label());
    let graph = format!("_{}_graph", n.ident);
    let pairs = |v: &[(String, String)]| v.iter().map(|(a, b)| format!("({}, {})", py_str(a), py_str(b))).collect::<Vec<_>>().join(", ");
    match subgraph_of(g, n) {
        Ok(s) => {
            let constant = format!("_{}_MODULE", n.ident.to_uppercase());
            let (ins, outs) = subgraph_keys(n, &g.all_state_fields(), &s.fields);
            format!(
                "{constant} = {source}\n\n\n\
                 @lru_cache(maxsize=None)\n\
                 def {graph}():\n    \"\"\"The workflow “{doc}” ({path}), from its generated module above.\"\"\"\n    \
                 module = _embedded_module({ident}, {constant})\n    return module.graph.compile({cache})\n\n\n\
                 {head}    return _subgraph_call({graph}(), state, [{ins}], [{outs}], json.loads({start}))\n",
                source = py_str(&s.module),
                doc = doc_escape(&s.name),
                path = doc_escape(n.cfg.subgraph.trim()),
                ident = py_str(&n.ident),
                cache = if s.cached { "cache=module._node_cache()" } else { "" },
                ins = pairs(&ins),
                outs = pairs(&outs),
                start = py_str(&s.start),
            )
        }
        Err(e) => format!(
            "def {graph}():\n    raise FileNotFoundError({})\n\n\n{head}    return _subgraph_call({graph}(), state, [], [], {{}})\n",
            py_str(&e)
        ),
    }
}

/// The workflow state for tools that read it (`ToolDef::reads_state`): the agent node sets it while its agent runs, the
/// tool body starts with `state = _state()`. A context variable, because the agent runs a graph of its own (LangGraph's
/// `InjectedState` would give that graph's messages, not the workflow's keys); tool calls in worker threads see it.
/// Same text in `tools/graphelier_run.py`.
pub const STATE_HELPER: &str = r#"_STATE = contextvars.ContextVar("graphelier_state", default=None)
_WRITES = contextvars.ContextVar("graphelier_writes", default=None)


def _state() -> dict:
    """The workflow state for a tool that reads it: a copy of the state its agent was called with."""
    return dict(_STATE.get() or {})


def _write_state(key: str, value) -> None:
    """A tool sets a state key; the node that ran the tool returns it with its own update."""
    writes = _WRITES.get()
    if writes is None or key not in writes[0]:
        raise ValueError(f"this tool may not write state.{key}: name it in the tool's \"Writes state keys\"")
    writes[1].append((key, value))


@contextlib.contextmanager
def _tools_see(state, writes=()):
    """While an agent runs, its tools that read the state (`_state()`) see this one. Gives a dict that holds, once the
    block ends, what they wrote: the last value of a key wins, lists written to the same key are joined."""
    written, calls = {}, []
    token, token_w = _STATE.set(state), _WRITES.set((tuple(writes), calls))
    try:
        yield written
    finally:
        _STATE.reset(token)
        _WRITES.reset(token_w)
        for key, value in calls:
            old = written.get(key)
            written[key] = old + value if isinstance(old, list) and isinstance(value, list) else value
"#;

/// The text a tool's exception becomes when `ToolDef::errors_to_model` is set (same in `tools/graphelier_run.py`).
pub const TOOL_ERROR_RETURN: &str = "return f\"error: {type(e).__name__}: {e}\"";

pub fn tool_def(t: &ToolDef) -> String {
    let params = t.described_params().unwrap_or_else(|| t.params.trim().to_string());
    let mut code = body(&t.code, "return \"\"");
    if t.errors_to_model {
        let inner: String = code.lines().map(|l| if l.trim().is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect();
        let back = if t.artifact { format!("{TOOL_ERROR_RETURN}, None") } else { TOOL_ERROR_RETURN.to_string() };
        code = format!("    try:\n{inner}    except Exception as e:  # errors go back to the model\n        {back}\n");
    }
    if t.reads_state {
        code = format!("    state = _state()  # a copy of the workflow state\n{code}");
    }
    let def = format!(
        "{}@tool{}\n{}def {}({}) -> {}:\n    \"\"\"{}\"\"\"\n{}\n",
        if t.models.trim().is_empty() { String::new() } else { format!("{}\n\n\n", t.models.trim_end()) },
        if t.artifact { "(response_format=\"content_and_artifact\")" } else { "" },
        if t.is_async { "async " } else { "" },
        t.name,
        params,
        if t.returns.trim().is_empty() { "str" } else { t.returns.trim() },
        doc_escape(&t.description),
        code.trim_end_matches('\n')
    );
    // agents call tools synchronously: an async tool gets a synchronous entry too
    if t.is_async { format!("{def}\n\n{} = _sync_also({})\n", t.name, t.name) } else { def }
}

const FMT_HELPER: &str = "def _fmt(template: str, state: dict) -> str:\n    \"\"\"Fill {state.key} placeholders from the graph state.\"\"\"\n    return re.sub(r\"\\{state\\.(\\w+)\\}\", lambda m: str(state.get(m.group(1), \"\")), template)\n";

pub const SHARED_PROMPT_HELPER: &str = r#"@lru_cache(maxsize=None)
def _shared_file(name: str) -> str:
    """The text of the shared instructions file, which must be inside GRAPHLR_PROJECT_DIR (else the current folder)."""
    root = os.path.realpath(os.environ.get("GRAPHLR_PROJECT_DIR") or os.environ.get("RELAY_PROJECT_DIR") or os.getcwd())
    path = os.path.realpath(os.path.join(root, name))
    up = os.path.relpath(path, root)
    if up == ".." or up.startswith(".." + os.sep):
        raise ValueError(f"shared instructions: {name} is outside the project folder {root}")
    secret = (".env", ".env.*", "*.env", "*.pem", "*.key", "*.p12", "*.pfx", "*.jks", "*.keystore", "*.p8", "id_rsa*", "id_dsa*", "id_ecdsa*", "id_ed25519*", ".netrc", ".npmrc", ".pypirc", ".git-credentials", "credentials.json", "secrets.json", "secrets.yml", "secrets.yaml", "service-account*.json")
    parts = up.lower().split(os.sep)
    if any(fnmatch.fnmatchcase(parts[-1], g) for g in secret) or {"secrets", ".secrets", ".env"} & set(parts[:-1]):
        raise ValueError(f"shared instructions: {name} looks like a file with secrets, so it is not read")
    try:
        with open(path, encoding="utf-8-sig") as f:
            return f.read().strip()
    except FileNotFoundError:
        raise ValueError(f"shared instructions: {name} does not exist in {root}") from None
    except (OSError, UnicodeDecodeError) as e:
        raise ValueError(f"shared instructions: could not read {name}: {e}") from None


def _with_shared(own: str, file: str = "", text: str = "") -> str:
    """The system prompt: the node's own, then the shared file (`file`, else LLM_SHARED_PROMPT_FILE), then `text`."""
    name = file or os.environ.get("LLM_SHARED_PROMPT_FILE", "").strip()
    parts = [own, _shared_file(name) if name else "", text.strip()]
    return "\n\n".join(p for p in parts if p.strip())


def _system_messages(own: str, file: str = "", text: str = "") -> list:
    from langchain_core.messages import SystemMessage

    system = _with_shared(own, file, text)
    return [SystemMessage(system)] if system else []
"#;

const SECTIONS_HELPER: &str = "def _sections(state: dict, items) -> str:\n    \"\"\"Labelled blocks for the outputs of earlier steps; empty values are left out.\"\"\"\n    out = \"\"\n    for label, key in items:\n        value = state.get(key)\n        if value not in (None, \"\", [], {}):\n            out += f\"\\n\\n## {label}\\n{value}\"\n    return out\n";

/// Tool-result clearing in chunks of `keep`, so the prompt cache keeps matching (same text as `graphelier_run.chunked_clear_edit`).
pub const CHUNKED_CLEAR_HELPER: &str = "class _ChunkedClearToolUses(ClearToolUsesEdit):\n    \"\"\"ClearToolUsesEdit that clears older tool results in chunks of `keep`, not one per call.\n\n    The plain edit clears everything but the latest `keep` results on every call once past\n    `trigger`, so each new result changes the conversation in the middle and the provider's\n    prompt cache stops matching (every call re-reads the whole history). Here the number of\n    cleared results only moves in steps of `keep`: the text sent stays the same for `keep`\n    tool results in a row, and between `keep` and 2 * `keep` recent results stay readable.\n    \"\"\"\n\n    def apply(self, messages, *, count_tokens):\n        from dataclasses import replace\n\n        from langchain_core.messages import ToolMessage\n\n        total = sum(isinstance(m, ToolMessage) for m in messages)\n        step = max(self.keep, 1)\n        cleared = max(0, (total - self.keep) // step * step)\n        ClearToolUsesEdit.apply(replace(self, keep=total - cleared), messages, count_tokens=count_tokens)\n        if not self.clear_tool_inputs:\n            return\n        # the Responses API repeats a call's arguments in the message content: empty those of cleared calls too\n        for i, m in enumerate(messages):\n            ids = (getattr(m, \"response_metadata\", None) or {}).get(\"context_editing\", {}).get(\"cleared_tool_inputs\")\n            if ids and isinstance(m.content, list):\n                blocks = [\n                    dict(b, arguments=\"{}\") if isinstance(b, dict) and b.get(\"type\") == \"function_call\" and b.get(\"call_id\") in ids else b\n                    for b in m.content\n                ]\n                messages[i] = m.model_copy(update={\"content\": blocks})\n";

/// Context editing of an agent; the node's numbers win, 0 = from the environment (design rule: no built-in values).
const CONTEXT_EDITS_HELPER: &str = "def _context_edits(keep: int = 0, trigger: int = 0) -> list:\n    \"\"\"Clearing of old tool results: keep the latest `keep` once the conversation passes `trigger` tokens.\n\n    Each number comes from the node, else LLM_KEEP_TOOL_RESULTS / LLM_CLEAR_AFTER. No `keep` = off,\n    no `trigger` = LangChain's own default. LLM_CLEAR_TOOL_INPUTS=1 also empties the arguments of the\n    cleared calls.\n    \"\"\"\n\n    def setting(name, own):\n        if own:\n            return own\n        value = os.environ.get(name, \"\").strip()\n        if not value:\n            return 0\n        try:\n            number = int(value)\n        except ValueError:\n            raise ValueError(f\"{name} must be a whole number, got {value!r}\") from None\n        if number < 0:\n            raise ValueError(f\"{name} must not be negative, got {value!r}\")\n        return number\n\n    keep = setting(\"LLM_KEEP_TOOL_RESULTS\", keep)\n    if not keep:\n        return []\n    trigger = setting(\"LLM_CLEAR_AFTER\", trigger)\n    inputs = os.environ.get(\"LLM_CLEAR_TOOL_INPUTS\", \"\").strip()\n    if inputs.lower() not in (\"\", \"0\", \"false\", \"no\", \"1\", \"true\", \"yes\"):\n        raise ValueError(f\"LLM_CLEAR_TOOL_INPUTS must be 1 or 0, got {inputs!r}\")\n    edit = _ChunkedClearToolUses(keep=keep, clear_tool_inputs=inputs.lower() in (\"1\", \"true\", \"yes\"), placeholder=CLEARED_PLACEHOLDER, **({\"trigger\": trigger} if trigger else {}))\n    return [ContextEditingMiddleware(edits=[edit])]\n";

/// Retry of a model call that failed mid-answer: `_stream_retry` inside an agent (after the model fallback list, so the
/// same model is tried again first), `_retried` around a router's or a Model node's call. The summarising call needs none:
/// LangChain makes up to three attempts itself. Same text in `tools/graphelier_run.py`.
pub const STREAM_RETRY_HELPER: &str = r#"def _retry_wait(model, error, tried):
    """Seconds before a model call that failed after the answer had started (an error sent in the stream, a dropped
    connection) is sent again, or None when the error is not one to retry or no retry is left. The provider's client
    library only retries before that. As many retries as the model has (the node's, else LLM_MAX_RETRIES, else the
    provider's own), waiting 5, 20, then 60 seconds."""
    name = type(error).__name__
    kinds = {base.__name__ for base in type(error).__mro__}  # langchain's own classes subclass the library's
    dropped = "APIConnectionError" in kinds and "APITimeoutError" not in kinds
    named = ("APIError", "OpenAIStreamServerError", "OpenAIResponsesServerError", "RemoteProtocolError", "ReadError")
    if not (dropped or name in named or getattr(error, "status_code", None) == 200):
        return None
    retries = getattr(model, "max_retries", None)
    if retries is None:
        retries = getattr(getattr(model, "root_client", None), "max_retries", 0)
    return min(5 * 4**tried, 60) if tried < retries else None


def _retried(model, call):
    """`call()`, a call of `model` made outside an agent, sent again as `_retry_wait` says. A `model` that wraps others and
    has no retries of its own (fallbacks, a changing tool choice) is not retried here: each of its models is."""
    import time

    tried = 0
    while True:
        try:
            return call()
        except Exception as error:
            seconds = _retry_wait(model, error, tried)
            if seconds is None:
                raise
        time.sleep(seconds)
        tried += 1


def _stream_retry() -> list:
    """The retry of `_retry_wait` for an agent's model calls: only the call is sent again and the conversation is kept,
    where one such error would end the run."""
    import asyncio

    from langchain.agents.middleware import AgentMiddleware

    class _StreamRetry(AgentMiddleware):
        def wrap_model_call(self, request, handler):
            return _retried(request.model, lambda: handler(request))

        async def awrap_model_call(self, request, handler):
            tried = 0
            while True:
                try:
                    return await handler(request)
                except Exception as error:
                    seconds = _retry_wait(request.model, error, tried)
                    if seconds is None:
                        raise
                await asyncio.sleep(seconds)
                tried += 1

    return [_StreamRetry()]
"#;

/// Limits on the model and tool calls of one agent run (`LLM_MAX_MODEL_CALLS`, `LLM_MAX_TOOL_CALLS`), and the note after a
/// streak of calls that only looked things up (`LLM_MAX_LOOKUPS`). Same text in `tools/graphelier_run.py`.
pub const CALL_LIMITS_HELPER: &str = r#"def _call_limits(model: int = 0, tools: int = 0) -> list:
    """Limits on the model and tool calls of one agent run: each the node's own number, else LLM_MAX_MODEL_CALLS /
    LLM_MAX_TOOL_CALLS (whole numbers), else no limit. The model limit ends the agent, the tool limit refuses further calls.
    Before the model limit is reached the agent is told how many calls are left, so it can still give its answer.
    LLM_MAX_LOOKUPS (unset = off): after this many model calls in a row that only read or searched, the agent is told
    to test an idea or answer, with every call until it does."""
    from langchain.agents.middleware import AgentMiddleware, ModelCallLimitMiddleware, ToolCallLimitMiddleware
    from langchain_core.messages import HumanMessage

    # Graphelier's tools that only look; any other tool may change or run something, so it ends a streak
    looks = {"list_dir", "read_file", "grep", "git_diff", "code_explore", "code_search", "code_node", "code_calls", "code_tests"}

    class _Warning(AgentMiddleware):
        def __init__(self, limit):
            super().__init__()
            self.limit = limit

        def _warned(self, request):
            note = self._note(request)
            # sent with this call only, after everything else: the history and the prompt cache stay as they are
            return request.override(messages=[*request.messages, HumanMessage(note)]) if note else request

        def wrap_model_call(self, request, handler):
            return handler(self._warned(request))

        async def awrap_model_call(self, request, handler):
            return await handler(self._warned(request))

    class _LookupWarning(_Warning):
        def _note(self, request):
            streak = 0
            for message in reversed(request.messages):
                if message.type == "tool":
                    continue
                calls = getattr(message, "tool_calls", None)
                if not calls or any(call["name"] not in looks for call in calls):
                    break
                streak += 1
            if streak < self.limit:
                return ""
            return (f"[Only looking] Your last {streak} model calls only read or searched: nothing was changed or run. Stop "
                    "collecting. If you have an idea of the cause, test it now with one edit or one command. If you cannot "
                    "test it, or already have what you need, give your final answer now in the required format, saying what "
                    "is still unproven.")

    class _CallLimitWarning(_Warning):
        def _note(self, request):
            used = request.state.get("run_model_call_count", 0)
            left = self.limit - used
            if not used or left > max(3, self.limit // 10):
                return ""
            return (f"[Call limit] {left} model call(s) left in this run, this one included. Stop exploring: finish only what "
                    "is essential and give your final answer now in the required format, saying what you did not do. "
                    "If the limit is reached first, your work is not reported.")

    def count(name, own):
        if own:
            return own
        value = os.environ.get(name, "").strip()
        if not value:
            return 0
        try:
            number = int(value)
        except ValueError:
            raise ValueError(f"{name} must be a whole number, got {value!r}") from None
        if number < 0:
            raise ValueError(f"{name} must not be negative, got {value!r}")
        return number

    limits = []
    tools = count("LLM_MAX_TOOL_CALLS", tools)
    if tools:
        limits.append(ToolCallLimitMiddleware(run_limit=tools))
    lookups = count("LLM_MAX_LOOKUPS", 0)
    if lookups:
        limits.append(_LookupWarning(lookups))
    model = count("LLM_MAX_MODEL_CALLS", model)
    if model:
        limits.append(ModelCallLimitMiddleware(run_limit=model, exit_behavior="end"))
        limits.append(_CallLimitWarning(model))
    return limits
"#;

/// `response_format=` of an agent with a structured answer (`NodeCfg::answer_fields`): the model fills the fields through
/// a tool named after the node (`ToolStrategy`, so any model that calls tools can do it); the agent's output key gets
/// them as a dict. Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const ANSWER_FORMAT_HELPER: &str = r#"def _answer_format(name: str, fields: list):
    """A structured answer: `fields` is [(name, type, description)]. The name `a.b` is field b of the object (or of each
    object of the list) `a`, listed before it. Types: str, int, float, bool, list[str], object, list[object] and
    enum:one|two; a trailing ? makes a field optional."""
    from langchain.agents.structured_output import ToolStrategy

    kinds = {"str": {"type": "string"}, "int": {"type": "integer"}, "float": {"type": "number"}, "bool": {"type": "boolean"}, "list[str]": {"type": "array", "items": {"type": "string"}}}
    schema = {"title": name, "description": "Give your answer with these fields.", "type": "object", "properties": {}, "required": []}
    objects = {"": schema}
    for path, kind, description in fields:
        parent, _, leaf = path.rpartition(".")
        optional = kind.endswith("?")
        kind = kind.rstrip("?")
        if kind in ("object", "list[object]"):
            objects[path] = {"type": "object", "properties": {}, "required": []}
            field = objects[path] if kind == "object" else {"type": "array", "items": objects[path]}
        elif kind.startswith("enum:"):
            field = {"type": "string", "enum": [choice.strip() for choice in kind[5:].split("|")]}
        else:
            field = dict(kinds[kind])
        if description:
            field["description"] = description
        objects[parent]["properties"][leaf] = field
        if not optional:
            objects[parent]["required"].append(leaf)
    return ToolStrategy(schema)
"#;

/// Summarising of long conversations (`SummarizationMiddleware`), env-first like `_context_edits`. Same text in
/// `tools/graphelier_run.py` (a `runtime` test compares them).
pub const SUMMARIZATION_HELPER: &str = r#"def _summarization(model, after: int = 0, keep: int = 0) -> list:
    """Summarising of older messages: past `after` tokens they are replaced by a summary the agent's model writes,
    keeping the latest `keep` messages as they are.

    "Past `after`" counts what the model was sent: the tokens the provider reported for the last call (old tool
    results may have been cleared from it, see `_context_edits`) plus the messages added since. Without a reported
    number it is an estimate of the whole history.

    Each number comes from the node, else LLM_SUMMARIZE_AFTER / LLM_SUMMARIZE_KEEP. No `after` = off, no `keep` =
    LangChain's own default. `model` makes the model; it is called only when summarising is on.
    """

    def setting(name, own):
        if own:
            return own
        value = os.environ.get(name, "").strip()
        if not value:
            return 0
        try:
            number = int(value)
        except ValueError:
            raise ValueError(f"{name} must be a whole number, got {value!r}") from None
        if number < 0:
            raise ValueError(f"{name} must not be negative, got {value!r}")
        return number

    after = setting("LLM_SUMMARIZE_AFTER", after)
    if not after:
        return []
    from langchain.agents.middleware import SummarizationMiddleware
    from langchain_core.messages.utils import count_tokens_approximately

    class _KeepTaskSummarization(SummarizationMiddleware):
        """SummarizationMiddleware that cannot lose the task.

        The plain one sends the summary model only the last 4000 tokens of the older messages, starting at a user
        message. An agent's only user message is its task, at the start: with large tool results nothing is left, and
        the history, task included, is replaced by "too long to summarize" without a model call. Here the model reads
        all older messages, the latest user message stays word for word, and no summary is an error.
        """

        def before_model(self, state, runtime):
            update = super().before_model(state, runtime)
            if update is None:
                return None

            def asked(m):
                return m.type == "human" and m.additional_kwargs.get("lc_source") != "summarization"

            clear, *messages = update["messages"]
            if not any(map(asked, messages)):
                messages = [m for m in state["messages"] if asked(m)][-1:] + messages
            return {"messages": [clear, *messages]}

        def _should_summarize(self, messages, total_tokens):
            # the history keeps the full text of cleared tool results: go by what the provider was really sent
            for i in range(len(messages) - 1, -1, -1):
                usage = getattr(messages[i], "usage_metadata", None)
                if usage and usage.get("total_tokens"):
                    total_tokens = usage["total_tokens"] + count_tokens_approximately(messages[i + 1:])
                    break
            return super()._should_summarize(messages, total_tokens)

        def _create_summary(self, messages):
            # the full history can be far larger than what was sent: leave out old tool output until it fits `after`
            messages = list(messages)
            size = count_tokens_approximately(messages)
            for i, m in enumerate(messages):
                if size <= after:
                    break
                if m.type == "tool":
                    short = m.model_copy(update={"content": "[earlier tool output left out]"})
                    saved = count_tokens_approximately([m]) - count_tokens_approximately([short])
                    if saved > 0:
                        messages[i], size = short, size - saved
            summary = super()._create_summary(messages)
            if not summary.strip() or summary == "Previous conversation was too long to summarize.":
                raise RuntimeError("summarising gave no summary; unset LLM_SUMMARIZE_AFTER (or the node's setting) to turn it off")
            return summary

    keep = setting("LLM_SUMMARIZE_KEEP", keep)
    return [_KeepTaskSummarization(model=model(), trigger=("tokens", after), trim_tokens_to_summarize=None, **({"keep": ("messages", keep)} if keep else {}))]
"#;

/// Model fallback (`ModelFallbackMiddleware`): the node's own models, else `LLM_FALLBACK_MODELS`, else off. Same text in
/// `tools/graphelier_run.py` (a `runtime` test compares them).
pub const MODEL_FALLBACK_HELPER: &str = r#"def _model_fallback(make, models=()) -> list:
    """Model fallback: when a model call fails, the same call goes to each of these models in turn.

    `models` are the node's own (provider:model), else LLM_FALLBACK_MODELS (comma separated). None = off.
    `make(name)` builds one with the agent's own settings (temperature, reasoning, timeout).
    """
    names = [m for m in models if m] or [m.strip() for m in os.environ.get("LLM_FALLBACK_MODELS", "").split(",") if m.strip()]
    if not names:
        return []
    from langchain.agents.middleware import ModelFallbackMiddleware

    return [ModelFallbackMiddleware(*[make(name) for name in names])]
"#;

/// Human approval of tool calls (`HumanInTheLoopMiddleware`). Same text in `tools/graphelier_run.py`.
pub const TOOL_APPROVAL_HELPER: &str = r#"def _tool_approval(names) -> list:
    """Human approval of tool calls: a call to one of `names` stops the run (an interrupt) until a person answers
    approve, edit (run it with other arguments) or reject (the model reads the reason). Needs a checkpointer.
    """
    if not names:
        return []
    from langchain.agents.middleware import HumanInTheLoopMiddleware

    allowed = {"allowed_decisions": ["approve", "edit", "reject"]}
    return [HumanInTheLoopMiddleware(interrupt_on={name: allowed for name in names}, description_prefix="Approve this tool call")]
"#;

/// MCP tools for an agent (`mcp.rs`). Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const MCP_HELPER: &str = r##"def _mcp_url_problem(url):
    """Why the address of an HTTP MCP server is refused, or None. The editor has the same rules with the same words
    (`mcp::http_url_problem`)."""
    from ipaddress import IPv6Address, ip_address

    if any(c.isspace() for c in url) or "\\" in url:
        return "the URL contains whitespace or a backslash"
    scheme, found, rest = url.partition("://")
    scheme = scheme.lower()
    if not found or scheme not in ("http", "https"):
        return "the URL must use https, or http for a loopback server"
    authority = re.split(r"[/?#]", rest)[0]
    if not authority or "@" in authority:
        return "the URL needs a host and cannot contain user information"
    if "#" in url:
        return "the URL cannot contain a fragment"

    def port(text):
        return re.fullmatch(r"\+?0*[0-9]{1,5}", text) and 0 < int(text) <= 65535

    if authority.startswith("["):
        host, closed, tail = authority[1:].partition("]")
        try:
            IPv6Address(host)
        except ValueError:
            closed = ""
        if not closed or "%" in host:
            return "the URL has an invalid host"
        if tail and not (tail.startswith(":") and port(tail[1:])):
            return "the URL has an invalid port"
    else:
        host, colon, number = authority.partition(":")
        if colon and not port(number):
            return "the URL has an invalid port"
    if not host or "[" in host or "]" in host or host.startswith("."):
        return "the URL has an invalid host or port"
    host = host.rstrip(".").lower()
    loopback = host == "localhost" or host.endswith(".localhost")
    try:
        ip = ip_address(host)
        loopback = loopback or ip.is_loopback and (ip.version == 4 or str(ip) == "::1")
    except ValueError:
        pass
    if scheme == "http" and not loopback:
        return "remote MCP URLs must use https; http is allowed only for localhost or a loopback address"
    return None


_MCP_LISTED = {}
_MCP_SESSIONS = {}  # name -> (event loop on its own thread, session, its tools) of a server that keeps one session


def _mcp_tools(name, server):
    """The tools of MCP server `name` (LangChain's MCP adapters), listed once per process and made callable from
    synchronous nodes: each call opens a session, runs the tool and returns its text. `server`: {"transport": "stdio",
    "command", "args", "env": [names of variables passed on]} or {"transport": "http", "url", "headers": {header: value,
    $VAR read from the environment}}, and "tools": the ones to keep (empty = all). Optional: "session": one session
    for the whole process, opened again after its server has stopped; "resources" / "prompts": also a tool that reads the server's resources / fills its prompts."""
    import asyncio
    import concurrent.futures
    import math
    import sys
    import threading

    try:
        from langchain_mcp_adapters.client import MultiServerMCPClient
    except ImportError as e:
        raise ImportError("MCP servers need the package langchain-mcp-adapters (pip install langchain-mcp-adapters)") from e
    from langchain_core.tools import StructuredTool

    def run(coro, loop=None):
        raw = (os.environ.get("GRAPHLR_MCP_TIMEOUT") or os.environ.get("RELAY_MCP_TIMEOUT") or "60").strip()
        try:
            seconds = float(raw)
        except ValueError:
            seconds = 0
        if not math.isfinite(seconds) or not seconds > 0:
            coro.close()
            raise ValueError(f"MCP server {name}: GRAPHLR_MCP_TIMEOUT must be a number of seconds above 0, not {raw!r}")

        async def limited():
            clock = asyncio.get_running_loop().time
            started = clock()
            try:
                return await asyncio.wait_for(coro, seconds)
            except Exception as e:
                # a client stopped by the limit may raise an error of its own instead of the timeout
                late = clock() - started >= seconds
                if not late and not isinstance(e, asyncio.TimeoutError):
                    raise
                raise TimeoutError(f"MCP server {name} did not answer within {raw} seconds (GRAPHLR_MCP_TIMEOUT)") from None

        if loop is not None:  # a kept session lives on its own loop
            return asyncio.run_coroutine_threadsafe(limited(), loop).result()
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            return asyncio.run(limited())
        with concurrent.futures.ThreadPoolExecutor(1) as pool:  # called from inside an event loop
            return pool.submit(asyncio.run, limited()).result()

    def need(k):
        if k not in os.environ:
            raise ValueError(f"MCP server {name}: {k} is not set")
        return os.environ[k]

    def text(out):
        out = out[0] if isinstance(out, tuple) else out
        if isinstance(out, list):
            return "\n".join(b.get("text", "") if isinstance(b, dict) else str(b) for b in out)
        return str(out)

    def connection():
        if server["transport"] == "http":
            problem = _mcp_url_problem(server["url"])
            if problem:
                raise ValueError(f"MCP server {name}: {problem}")
            headers = {k: re.sub(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", lambda m: need(m.group(1)), v) for k, v in server.get("headers", {}).items()}
            return {"transport": "streamable_http", "url": server["url"], "headers": headers}
        env = {k: need(k) for k in server.get("env", [])}
        return {"transport": "stdio", "command": server["command"], "args": list(server.get("args", [])), "env": env}

    def client():
        return MultiServerMCPClient({name: connection()})

    def kept():
        """The one session of this server, opened on first use and held until the process ends."""
        with _MCP_SESSIONS.setdefault("", threading.Lock()):
            if name not in _MCP_SESSIONS:
                opened, ready, loop = client(), concurrent.futures.Future(), asyncio.new_event_loop()
                threading.Thread(target=loop.run_forever, daemon=True).start()

                async def hold():
                    try:
                        async with opened.session(name) as session:
                            ready.set_result(session)
                            await asyncio.Event().wait()
                    except BaseException as e:  # noqa: BLE001 - reported to whoever asked for the session
                        if not ready.done():
                            ready.set_exception(e)

                asyncio.run_coroutine_threadsafe(hold(), loop)

                async def opening():
                    return await asyncio.wrap_future(ready)

                _MCP_SESSIONS[name] = (loop, run(opening()), {})
            return _MCP_SESSIONS[name]

    def alive(loop, session):
        """False once the kept session's server has gone. One that is only slow to answer counts as there."""

        async def ping():
            try:
                await asyncio.wait_for(session.send_ping(), 5)
            except asyncio.TimeoutError:
                return True
            except Exception as e:  # noqa: BLE001 - a closed stream, a session the server ended
                return getattr(getattr(e, "error", None), "code", None) == -32601  # the server has no ping
            return True

        return asyncio.run_coroutine_threadsafe(ping(), loop).result()

    def live():
        """The kept session, opened again when its server has stopped since it was last used."""
        entry = kept()
        if alive(entry[0], entry[1]):
            return entry
        with _MCP_SESSIONS[""]:
            if _MCP_SESSIONS.get(name) is entry:  # another thread may have opened the new one already
                del _MCP_SESSIONS[name]
                print(f"MCP server {name} stopped: opening a new session (what the old one held is gone)", file=sys.stderr, flush=True)
        return kept()

    def using(make):
        """Runs `make(session)` in this server's session: the kept one, else one of its own."""
        if server.get("session"):
            loop, session, _ = live()
            return run(make(session), loop)

        async def once():
            async with client().session(name) as session:
                return await make(session)

        return run(once())

    if name not in _MCP_LISTED:
        if server.get("session"):
            from langchain_mcp_adapters.tools import load_mcp_tools

            _MCP_LISTED[name] = using(load_mcp_tools)
        else:
            _MCP_LISTED[name] = run(client().get_tools(server_name=name))
    def call(tool, args):
        if not server.get("session"):
            return run(tool.ainvoke(args))
        # a listed tool is bound to the session it was listed in: take the one of the session that is open now
        loop, session, tools = live()
        if not tools:
            from langchain_mcp_adapters.tools import load_mcp_tools

            tools.update((t.name, t) for t in run(load_mcp_tools(session), loop))
        if tool.name not in tools:
            raise ValueError(f"MCP server {name}: it no longer has the tool {tool.name!r}")
        return run(tools[tool.name].ainvoke(args), loop)

    keep = set(server.get("tools") or [])
    out = [
        StructuredTool(name=t.name, description=t.description or t.name, args_schema=t.args_schema, func=(lambda t: lambda **kw: text(call(t, kw)))(t))
        for t in _MCP_LISTED[name]
        if not keep or t.name in keep
    ]
    if server.get("resources"):
        known = "".join(f"\n- {r.uri}: {r.description or r.name}" for r in using(lambda s: s.list_resources()).resources)

        def read_resource(uri: str) -> str:
            got = using(lambda s: s.read_resource(uri))
            return "\n".join(getattr(c, "text", None) or f"(binary content, {c.mimeType})" for c in got.contents)

        about = f"Read a resource of the {name} server by its URI." + (f" Resources:{known}" if known else "")
        out.append(StructuredTool.from_function(read_resource, name=f"{name}_read_resource", description=about))
    if server.get("prompts"):
        known = "".join(f"\n- {p.name}({', '.join(a.name for a in p.arguments or [])}): {p.description or ''}" for p in using(lambda s: s.list_prompts()).prompts)

        def get_prompt(prompt: str, arguments: dict | None = None) -> str:
            got = using(lambda s: s.get_prompt(prompt, {k: str(v) for k, v in (arguments or {}).items()}))
            return "\n".join(f"{m.role}: {getattr(m.content, 'text', None) or m.content}" for m in got.messages)

        about = f"Get a prompt of the {name} server, filled with its arguments." + (f" Prompts:{known}" if known else "")
        out.append(StructuredTool.from_function(get_prompt, name=f"{name}_get_prompt", description=about))
    return out
"##;

/// An LLM router's question and how its answer is read. Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
/// The default instruction gives the prompt routers always had.
pub const ASK_ROUTE_HELPER: &str = r#"def _routes(reply, routes, router="") -> list:
    """The routes a reply names, for a router that may take several; the last route, with a note, when it names none."""
    text = str(reply or "").lower()
    found = [str(name) for name, _ in routes if re.search(r"(?<![\w-])" + re.escape(str(name).lower()) + r"(?![\w-])", text)]
    return found or [_route(reply, routes, router)]


def _ask_route(llm, prompt, routes, router="", instruction="", structured=False, several=False, send=None):
    """An LLM router's choice. The prompt gets the routes with their descriptions, then the instruction ({routes} = the
    names; empty = a default for the mode). `structured`: the model answers through a tool whose routes must be among the
    names (LangChain `with_structured_output`); otherwise its reply is read by `_route`. `several`: a list of routes,
    which run in parallel. `send`, as (state, key, {route: nodes}): the model gives each route it uses a task, and every
    node of that route runs once per task (LangGraph `Send`), the task in the state key."""
    prompt = _guard_value(prompt, _guardrails([]))
    names = [n for n, _ in routes]
    default = "Answer with exactly one of: {routes}"
    if several:
        default = "Answer with one or more of: {routes}, separated by commas."
    if send:
        default = "Give one task for each piece of work, choosing its route from: {routes}. A route may get several tasks."
    text = (instruction or default).replace("{routes}", ", ".join(names))
    prompt = prompt + "\n\nRoutes:\n" + "\n".join(f"- {n}: {d}" for n, d in routes) + "\n\n" + text
    if not structured and not send:
        reply = _text(_retried(llm, lambda: llm.invoke(prompt)).content)
        return _routes(reply, routes, router) if several else _route(reply, routes, router)
    one = {"type": "string", "enum": names}
    if send:
        task = {"type": "object", "properties": {"route": one, "input": {"type": "string", "description": "What this task is about."}}, "required": ["route", "input"]}
        title, fields = "choose_tasks", {"tasks": {"type": "array", "items": task, "minItems": 1}}
    elif several:
        title, fields = "choose_routes", {"routes": {"type": "array", "items": one, "minItems": 1}}
    else:
        title, fields = "choose_route", {"route": one}
    fields["reason"] = {"type": "string", "description": "One sentence: why."}
    schema = {"title": title, "description": "The route to take.", "type": "object", "properties": fields, "required": list(fields)}
    answer = _retried(llm, lambda: llm.with_structured_output(schema).invoke(prompt))
    answer = answer if isinstance(answer, dict) else {}
    if send:
        state, key, nodes = send
        sends = [Send(node, {**state, key: t.get("input", "")}) for t in answer.get("tasks") or [] for node in nodes.get(t.get("route"), [])]
        return sends or [_route("", routes, router)]
    if several:
        return [n for n in names if n in (answer.get("routes") or [])] or [_route("", routes, router)]
    return _route(answer.get("route", ""), routes, router)
"#;

/// Reads the `STATUS:` / `VERDICT:` line of a report for deterministic routing (same text in `tools/graphelier_run.py`).
pub const STATUS_HELPER: &str = "def _status(text) -> str:\n    \"\"\"The value of the first `STATUS: x` or `VERDICT: x` line of a report, in lower case (\"\" when there is none).\n\n    Lets a router rule compare exactly (`status(state.test_report) == \"pass\"` never matches `pass_needs_seam`)\n    instead of asking a model. Markdown around the label (`**STATUS:** pass`, `# Verdict: approve`) is ignored.\n    \"\"\"\n    for line in str(text or \"\").splitlines():\n        m = re.match(r\"[\\s#>*`]*(?:status|verdict)[\\s*`]*:[\\s*`]*([\\w-]+)\", line, re.I)\n        if m:\n            return m.group(1).lower()\n    return \"\"\n";

/// How an LLM router reads its model's reply. The same text is in `tools/graphelier_run.py` (a `runtime` test compares them).
/// A route is taken when the whole reply or its first line is its name (markdown, quotes and punctuation around it
/// ignored), or when exactly one name appears as a whole word (`pass` is not found in `pass_needs_seam`). Otherwise the
/// last route is taken, as before, but no longer silently: a line on stderr names the reply (the run log shows it).
pub const ROUTE_HELPER: &str = r#"def _route(reply, routes, router="") -> str:
    """The route an LLM router's reply names; the last route, with a note on stderr, when it names none or several."""
    text = str(reply or "").strip()
    names = [str(name) for name, _ in routes]
    lower = [name.lower() for name in names]

    def bare(s):
        return s.strip().strip("*`'\".:;!,()[]#> ").strip().lower()

    for candidate in (bare(text), bare(text.splitlines()[0]) if text else ""):
        if candidate in lower:
            return names[lower.index(candidate)]
    found = [names[i] for i, name in enumerate(lower) if re.search(r"(?<![\w-])" + re.escape(name) + r"(?![\w-])", text.lower())]
    if len(found) == 1:
        return found[0]
    import sys

    why = "names several routes (" + ", ".join(found) + ")" if found else "names no route"
    print(f"{router or 'router'}: the model's reply {text[:200]!r} {why}; taking the last route {names[-1]!r}", file=sys.stderr)
    return names[-1]
"#;

/// `temperature=` from an environment variable (an LLM router's, when the node sets none). Same text in `tools/graphelier_run.py`.
pub const ENV_TEMPERATURE_HELPER: &str = r#"def _env_temperature(name: str) -> dict:
    """`temperature=` from the environment variable `name`; nothing when it is unset (the provider's default)."""
    value = os.environ.get(name, "").strip()
    if not value:
        return {}
    try:
        return {"temperature": float(value)}
    except ValueError:
        raise ValueError(f"{name} must be a number, got {value!r}") from None
"#;

/// The reducer of `messages` where nodes side by side trim it (same text in `tools/graphelier_run.py`).
const ADD_MESSAGES_HELPER: &str = r#"def _add_messages(left, right):
    """`add_messages` that lets a message be removed twice: agents side by side each trim the history they were given,
    so both may drop the same old message."""
    from langchain_core.messages import RemoveMessage
    from langgraph.graph.message import REMOVE_ALL_MESSAGES

    if isinstance(right, list):
        there = {m.id for m in left or []}
        right = [m for m in right if not (isinstance(m, RemoveMessage) and m.id != REMOVE_ALL_MESSAGES and m.id not in there)]
    return add_messages(left, right)"#;

const TRIM_HISTORY_HELPER: &str = r#"def _trim_history(state, new: list, keep: int = 0, tokens: int = 0, beside: bool = False) -> list:
    """The update of the shared `messages` history: `new`, and when the history would pass `keep` messages or about
    `tokens` tokens, the older ones are removed (the latest message always stays). Each limit comes from the node, else
    LLM_HISTORY_MESSAGES / LLM_HISTORY_TOKENS; neither = keep everything. It replaces the whole list; with `beside`
    (another node writes the history in the same step) it removes single messages, so the others' are not lost."""
    limits = []
    for name, own in (("LLM_HISTORY_MESSAGES", keep), ("LLM_HISTORY_TOKENS", tokens)):
        value = "" if own else os.environ.get(name, "").strip()
        if value:
            try:
                own = int(value)
            except ValueError:
                raise ValueError(f"{name} must be a whole number, got {value!r}") from None
            if own < 0:
                raise ValueError(f"{name} must not be negative, got {value!r}")
        limits.append(own)
    keep, tokens = limits
    if not keep and not tokens:
        return new
    messages = [*state.get("messages", []), *new]
    start = max(0, len(messages) - keep) if keep else 0
    if tokens:
        from langchain_core.messages.utils import count_tokens_approximately

        sizes = [count_tokens_approximately([m]) for m in messages[start:]]
        dropped, total = 0, sum(sizes)
        while dropped < len(sizes) - 1 and total > tokens:
            total -= sizes[dropped]
            dropped += 1
        start += dropped
    if not start:
        return new
    while start < len(messages) and getattr(messages[start], "type", "") == "tool":  # a tool result without its request is refused by providers
        start += 1
    if not beside:
        return [RemoveMessage(id=REMOVE_ALL_MESSAGES), *messages[start:]]
    old = len(messages) - len(new)
    gone = [RemoveMessage(id=m.id) for m in messages[:min(start, old)] if getattr(m, "id", None)]
    return [*gone, *messages[max(start, old):]]"#;

pub const GUARDRAILS_HELPER: &str = r#"def _guardrails(types: list, strategy: str = "", pattern: str = "") -> list:
    """Guardrails of an agent's model calls: personal data (email, credit_card, ip, mac_address, url) is redacted,
    masked, hashed or refused, and text matching `pattern` stops the run. Each comes from the node, else
    LLM_PII_TYPES / LLM_PII_STRATEGY / LLM_BLOCK_PATTERN; neither = off. Every message the model is given or answers
    with is checked, history included, and the arguments of the tools it asks for. State keys a run was given keep
    their text."""
    types = types or [t.strip() for t in os.environ.get("LLM_PII_TYPES", "").split(",") if t.strip()]
    strategy = strategy or os.environ.get("LLM_PII_STRATEGY", "").strip()
    pattern = pattern or os.environ.get("LLM_BLOCK_PATTERN", "")
    known = ("email", "credit_card", "ip", "mac_address", "url")
    for t in types:
        if t not in known:
            raise ValueError(f"LLM_PII_TYPES: {t!r} is not one of {', '.join(known)}")
    if strategy and strategy not in ("redact", "mask", "hash", "block"):
        raise ValueError(f"LLM_PII_STRATEGY must be redact, mask, hash or block, got {strategy!r}")
    if not types and not pattern:
        return []
    from langchain.agents.middleware import PIIMiddleware

    class _EveryMessage(PIIMiddleware):
        """PIIMiddleware checks only the latest user message and reply; earlier history would reach the model."""

        def _clean(self, state):
            changed = []
            for message in state["messages"]:
                blocks = message.content if isinstance(message.content, list) else [message.content]
                out, hit = [], False
                for block in blocks:
                    text = block if isinstance(block, str) else block.get("text") if isinstance(block, dict) else None
                    if text:
                        new, found = self._process_content(text)
                        if found:
                            block, hit = new if isinstance(block, str) else {**block, "text": new}, True
                    out.append(block)
                update = {"content": out if isinstance(message.content, list) else out[0]} if hit else {}
                calls = getattr(message, "tool_calls", None) or []
                cleaned = [{**call, "args": _guard_value(call["args"], [self])} for call in calls]
                if cleaned != calls:
                    update["tool_calls"] = cleaned
                if update:
                    changed.append(message.model_copy(update=update))
            return {"messages": changed} if changed else None

        def before_model(self, state, runtime):
            return self._clean(state)

        def after_model(self, state, runtime):
            return self._clean(state)

    how = {"strategy": strategy} if strategy else {}
    found = [_EveryMessage(t, **how) for t in types]
    if pattern:
        found.append(_EveryMessage("blocked_text", detector=pattern, strategy="block"))
    return found"#;

/// `_guardrails` outside an agent's middleware: a list of messages, or any value that goes on (a router's prompt, a
/// structured answer, tool arguments).
pub const GUARD_HELPER: &str = r#"def _guard(messages: list, guards: list) -> list:
    """`messages` as the guardrails leave them (they redact, or raise)."""
    for guard in guards:
        messages = [((guard._clean({"messages": [m]}) or {}).get("messages") or [m])[0] for m in messages]
    return messages


def _guard_value(value, guards: list):
    """`value` (text, or lists and dicts of it) as the guardrails leave the text in it."""
    from langchain_core.messages import AIMessage

    if isinstance(value, str):
        return _guard([AIMessage(value)], guards)[0].content if guards else value
    if isinstance(value, list):
        return [_guard_value(v, guards) for v in value]
    if isinstance(value, dict):
        return {k: _guard_value(v, guards) for k, v in value.items()}
    return value"#;

pub const MODEL_STEP_HELPER: &str = r#"def _turn_start(messages: list) -> int:
    """Where the current turn of a drawn loop begins: after the latest user message."""
    return next((i + 1 for i in range(len(messages) - 1, -1, -1) if getattr(messages[i], "type", "") == "human"), 0)


def _limit(name: str, own: int = 0) -> int:
    """A call limit: the node's own number, else the variable `name`, else 0 (no limit)."""
    if own:
        return own
    value = os.environ.get(name, "").strip()
    if not value:
        return 0
    try:
        number = int(value)
    except ValueError:
        raise ValueError(f"{name} must be a whole number, got {value!r}") from None
    if number < 0:
        raise ValueError(f"{name} must not be negative, got {value!r}")
    return number


def _with_model_fallbacks(llm, make, models=()):
    """`llm`, and when a call to it fails the same call goes to each of these models in turn: the node's own, else
    LLM_FALLBACK_MODELS (comma separated). `make(name)` builds one like `llm`."""
    names = [m for m in models if m] or [m.strip() for m in os.environ.get("LLM_FALLBACK_MODELS", "").split(",") if m.strip()]
    if not names:
        return llm
    from langchain_core.runnables import RunnableLambda

    def again(model):  # the same model is tried again before the next one takes over
        return RunnableLambda(lambda messages: _retried(model, lambda: model.invoke(messages)))

    return again(llm).with_fallbacks([again(make(name)) for name in names])


def _model_step(state, llm, system: str, prompt: str, key: str, guards: list, keep: int = 0, max_calls: int = 0, summarize=(), keep_tokens: int = 0, beside: bool = False) -> dict:
    """One model call of a drawn agent loop over state.messages. `prompt` opens a turn; coming back from the tools adds
    nothing. The reply goes into `messages` (with its tool calls) and, once it asks for no tool, into `key`.
    `max_calls` (else LLM_MAX_MODEL_CALLS) limits the calls of one turn; `summarize` (see `_summarization`) replaces
    older messages with a summary first."""
    from langchain_core.messages import AIMessage, HumanMessage, SystemMessage

    messages = list(state.get("messages", []))
    new = []
    if prompt and not (messages and getattr(messages[-1], "type", "") == "tool"):
        new.append(_guard([HumanMessage(prompt)], guards)[0])
    history, cleared = [*messages, *new], []
    update = summarize[0].before_model({"messages": _guard(history, guards)}, None) if summarize else None
    if update:
        cleared, history = update["messages"][:1], update["messages"][1:]
    limit = _limit("LLM_MAX_MODEL_CALLS", max_calls)
    used = sum(1 for m in history[_turn_start(history):] if getattr(m, "tool_calls", None)) if limit else 0
    if limit and used >= limit:
        reply = AIMessage(f"Model call limit reached: {used} of {limit} calls in this turn.")
    else:
        asked = [*([SystemMessage(system)] if system else []), *history]
        sent = _guard(asked, guards)
        reply = _guard([_retried(llm, lambda: llm.invoke(sent))], guards)[0]
    added = [*cleared, *history, reply] if cleared else [*new, reply]
    if getattr(reply, "tool_calls", None):
        return {"messages": added}
    if keep >= 0:
        if cleared:
            trimmed = _trim_history({}, [*history, reply], keep, keep_tokens)
            added = trimmed if trimmed[0].__class__.__name__ == "RemoveMessage" else added
        else:
            added = _trim_history(state, added, keep, keep_tokens, beside)
    out = {"messages": added}
    if key:
        out[key] = _text(reply.content)
    return out"#;

/// The Tool node of a drawn loop. Same text in `tools/graphelier_run.py`.
pub const LOOP_TOOLS_HELPER: &str = r#"def _loop_tools(tools, ask=(), max_calls=0, writes=()):
    """The Tool node of a drawn agent loop: `tools` (a ToolNode) runs the calls of the latest reply, and its tools see
    the workflow state. A call to a tool named in `ask` waits for a person first (the same interrupt as an agent's
    "ask first": approve, edit or reject). `max_calls` (else LLM_MAX_TOOL_CALLS) limits the calls of one turn."""

    def run(state, config):
        messages = list(state.get("messages", []))
        last = messages[-1] if messages else None
        calls = list(getattr(last, "tool_calls", None) or [])
        refused, edited = {}, {}
        limit = _limit("LLM_MAX_TOOL_CALLS", max_calls)
        if limit:
            done = sum(1 for m in messages[_turn_start(messages):] if getattr(m, "type", "") == "tool")
            for c in calls[max(0, limit - done):]:
                refused[c["id"]] = "Tool call limit exceeded. Do not make additional tool calls."
        gated = [c for c in calls if c["name"] in ask and c["id"] not in refused]
        if gated:
            from langgraph.types import interrupt

            answer = interrupt({
                "action_requests": [{"name": c["name"], "args": c["args"], "description": f"Approve this tool call: {c['name']}"} for c in gated],
                "review_configs": [{"action_name": c["name"], "allowed_decisions": ["approve", "edit", "reject"]} for c in gated],
            })
            decisions = answer["decisions"]
            if len(decisions) != len(gated):
                raise ValueError(f"{len(gated)} tool call(s) wait for approval, but {len(decisions)} decision(s) came back")
            for c, decision in zip(gated, decisions):
                if decision["type"] == "edit":
                    edited[c["id"]] = {**c, "args": decision["edited_action"]["args"], "name": decision["edited_action"]["name"]}
                elif decision["type"] == "reject":
                    refused[c["id"]] = decision.get("message") or "not approved"
                elif decision["type"] != "approve":
                    raise ValueError(f"unknown decision {decision['type']!r}: approve, edit or reject")
        changed = [edited.get(c["id"], c) for c in calls]
        allowed = [c for c in changed if c["id"] not in refused]
        results, written = [], {}
        if allowed or not calls:
            asked = [*messages[:-1], last.model_copy(update={"tool_calls": allowed})] if calls else messages
            with _tools_see(state, writes) as written:
                out = tools.invoke({**state, "messages": asked}, config)
            if not isinstance(out, dict):
                return out
            results = list(out["messages"])
        if refused:
            from langchain_core.messages import ToolMessage

            results += [ToolMessage(content=refused[c["id"]], tool_call_id=c["id"], name=c["name"], status="error") for c in calls if c["id"] in refused]
            order = [c["id"] for c in calls]
            results.sort(key=lambda m: order.index(m.tool_call_id))
        if edited:  # the history shows what really ran (same message id: replaced in place)
            results = [last.model_copy(update={"tool_calls": changed}), *results]
        return {"messages": results, **written}

    return run"#;

/// `key_func=` of a cached node. Same text in `tools/graphelier_run.py`, which passes the definition (`_workflow_bytes`).
pub const CACHE_KEY_HELPER: &str = r#"def _cache_key(workflow: bytes = b""):
    """The key of a cached node: its input and the `workflow` (this file, when not given). LangGraph's own key has only names
    and the input, and a cached result includes where the run goes next: with a CACHE_URL that outlives the process, a
    workflow that was edited, or another one, would get results that are not its own."""
    import hashlib

    from langgraph.types import CachePolicy

    if not workflow:
        try:
            with open(__file__, "rb") as f:
                workflow = f.read()
        except (NameError, OSError):  # not run from a file
            workflow = __name__.encode()
    version, of_input = hashlib.sha256(workflow).digest(), CachePolicy().key_func

    def key(*args, **kwargs):
        made = of_input(*args, **kwargs)
        return version + (made.encode() if isinstance(made, str) else made)

    return key
"#;

/// The node cache of a graph with cached nodes. Same text in `tools/graphelier_run.py`.
pub const CACHE_HELPER: &str = r#"def _node_cache():
    """Where cached node results are kept, from CACHE_URL: in memory (unset or "memory"), sqlite:PATH (or a path ending
    in .db) or redis://.... A durable one also serves later runs of the same workflow (`_cache_key`)."""
    url = os.environ.get("CACHE_URL", "").strip()
    if url in ("", "memory"):
        from langgraph.cache.memory import InMemoryCache

        return InMemoryCache()
    if url.startswith("sqlite:") or url.endswith((".db", ".sqlite", ".sqlite3")):
        try:
            from langgraph.cache.sqlite import SqliteCache
        except ImportError:
            raise ImportError("CACHE_URL names a SQLite file: pip install langgraph-checkpoint-sqlite") from None
        path = url[len("sqlite:"):] if url.startswith("sqlite:") else url
        return SqliteCache(path=path[2:] if path.startswith("//") else path)
    if url.startswith(("redis://", "rediss://")):
        try:
            from langgraph.cache.redis import RedisCache
            from redis import Redis
        except ImportError:
            raise ImportError("CACHE_URL names a Redis server: pip install redis") from None
        return RedisCache(Redis.from_url(url))
    scheme = url.split("://")[0] + "://..." if "://" in url else "a value"
    raise ValueError(f"CACHE_URL must be memory, sqlite:PATH (or a path ending in .db) or redis://..., got {scheme}")
"#;

/// The checkpointer of a compiled graph, from `CHECKPOINT_URL` (same text in `tools/graphelier_run.py`; a `runtime` test
/// compares them). Graphelier's own runs remove the variable first (`tools/graphelier_runner.py`): checkpoints hold raw
/// state the scrubber has not seen, so the app never writes them to disk.
pub const CHECKPOINTER_HELPER: &str = r#"def _checkpointer(needed: bool):
    """The graph's checkpointer, from CHECKPOINT_URL: memory, sqlite:PATH (or a path ending in .db) or postgresql://...
    Unset: an in-memory one when the graph needs it (human input, breakpoints, or asked for), else none."""
    url = os.environ.get("CHECKPOINT_URL", "").strip()
    if url == "memory" or (not url and needed):
        from langgraph.checkpoint.memory import InMemorySaver

        return InMemorySaver()
    if not url:
        return None
    if url.startswith("sqlite:") or url.endswith((".db", ".sqlite", ".sqlite3")):
        try:
            import sqlite3

            from langgraph.checkpoint.sqlite import SqliteSaver
        except ImportError:
            raise ImportError("CHECKPOINT_URL names a SQLite file: pip install langgraph-checkpoint-sqlite") from None
        path = url[len("sqlite:"):] if url.startswith("sqlite:") else url
        path = path[2:] if path.startswith("//") else path
        return SqliteSaver(sqlite3.connect(path, check_same_thread=False))
    if url.startswith(("postgres://", "postgresql://")):
        try:
            from langgraph.checkpoint.postgres import PostgresSaver
            from psycopg import Connection
            from psycopg.rows import dict_row
        except ImportError:
            raise ImportError("CHECKPOINT_URL names a Postgres database: pip install langgraph-checkpoint-postgres psycopg[binary]") from None
        saver = PostgresSaver(Connection.connect(url, autocommit=True, prepare_threshold=0, row_factory=dict_row))
        saver.setup()
        return saver
    scheme = url.split("://")[0] + "://..." if "://" in url else "a value"
    raise ValueError(f"CHECKPOINT_URL must be memory, sqlite:PATH (or a path ending in .db) or postgresql://..., got {scheme}")
"#;

/// Tool choice and parallel tool calls. Same text in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const TOOL_SETTINGS_HELPER: &str = r#"def _tool_settings(choice: str = "", parallel=None) -> tuple:
    """How a model uses its tools. `choice`: auto, required, none or a tool name (else LLM_TOOL_CHOICE); `parallel`:
    may one reply call several tools (else LLM_PARALLEL_TOOL_CALLS, 1 or 0). Empty / None = the provider's default."""
    choice = choice or os.environ.get("LLM_TOOL_CHOICE", "").strip()
    if parallel is None:
        value = os.environ.get("LLM_PARALLEL_TOOL_CALLS", "").strip().lower()
        if value not in ("", "0", "false", "no", "1", "true", "yes"):
            raise ValueError(f"LLM_PARALLEL_TOOL_CALLS must be 1 or 0, got {value!r}")
        parallel = value in ("1", "true", "yes") if value else None
    return choice, parallel


def _forces_a_call(choice: str) -> bool:
    return choice not in ("", "auto", "none")


def _tool_binding(model, choice: str, parallel) -> dict:
    """The settings as `bind_tools` arguments. Claude's `none` is spelled out: LangChain takes the word for the name of a
    tool, and the API refuses the parallel setting beside it."""
    if choice == "none" and "anthropic" in str(getattr(model, "_llm_type", "")):
        return {"tool_choice": {"type": "none"}}
    settings = {} if parallel is None else {"parallel_tool_calls": parallel}
    if choice:
        settings["tool_choice"] = "any" if choice == "required" else choice
    return settings


def _tool_options(choice: str = "", parallel=None) -> list:
    """The tool settings (`_tool_settings`) as agent middleware. A choice that forces a call holds only until the first
    tool result, or the agent could never answer."""
    choice, parallel = _tool_settings(choice, parallel)
    if not choice and parallel is None:
        return []
    from langchain.agents.middleware import wrap_model_call

    @wrap_model_call
    def tool_options(request, handler):
        answered = bool(request.messages) and request.messages[-1].type == "tool"
        applies = request.response_format is None and not (answered and _forces_a_call(choice))
        settings = _tool_binding(request.model, choice if applies else "", parallel)
        changes = {"tool_choice": settings.pop("tool_choice")} if "tool_choice" in settings else {}
        if settings:
            changes["model_settings"] = {**request.model_settings, **settings}
        return handler(request.override(**changes))

    return [tool_options]


def _bind_tools(model, tools, choice: str = "", parallel=None):
    """`model.bind_tools(tools)` with the tool settings (`_tool_settings`), for the Model node of a drawn loop."""
    choice, parallel = _tool_settings(choice, parallel)
    chosen = model.bind_tools(tools, **_tool_binding(model, choice, parallel))
    if not _forces_a_call(choice):
        return chosen
    from langchain_core.runnables import RunnableLambda

    free = model.bind_tools(tools, **_tool_binding(model, "", parallel))
    return RunnableLambda(lambda messages: _retried(model, lambda: (free if messages and messages[-1].type == "tool" else chosen).invoke(messages)))
"#;

/// `**_llm_options(..)` of every model call: the same text is in `tools/graphelier_run.py` (a `runtime` test compares them).
pub const LLM_OPTIONS_HELPER: &str = r#"def _llm_options(reasoning: str = "", **own) -> dict:
    """Request options of a model call. Each is the node's own value (`own`: timeout, max_retries, max_tokens, top_p, seed;
    `extra` and `reasoning`), else its environment variable, else unset (the provider's default): LLM_TIMEOUT (seconds),
    LLM_MAX_RETRIES, LLM_MAX_TOKENS (output length), LLM_TOP_P (0 to 1), LLM_SEED, LLM_REASONING_EFFORT."""
    options = {}
    for name, key, cast in (
        ("LLM_TIMEOUT", "timeout", float),
        ("LLM_MAX_RETRIES", "max_retries", int),
        ("LLM_MAX_TOKENS", "max_tokens", int),
        ("LLM_TOP_P", "top_p", float),
        ("LLM_SEED", "seed", int),
    ):
        if own.get(key) is not None:
            options[key] = own[key]
            continue
        value = os.environ.get(name, "").strip()
        if not value:
            continue
        try:
            options[key] = cast(value)
        except ValueError:
            raise ValueError(f"{name} must be a number, got {value!r}") from None
        if key == "max_tokens" and options[key] < 1:
            raise ValueError(f"LLM_MAX_TOKENS must be at least 1, got {value!r}")
        if key == "top_p" and not 0 <= options[key] <= 1:
            raise ValueError(f"LLM_TOP_P must be between 0 and 1, got {value!r}")
    effort = reasoning or os.environ.get("LLM_REASONING_EFFORT", "").strip().lower()
    if effort:
        if effort not in ("none", "minimal", "low", "medium", "high", "xhigh", "max"):
            raise ValueError(f"LLM_REASONING_EFFORT must be one of none, minimal, low, medium, high, xhigh, max, got {effort!r}")
        options["reasoning_effort"] = effort
    # further arguments of the provider's chat model, a JSON object; the node's replaces the variable's
    name, text = ("The node's provider arguments", own["extra"]) if own.get("extra") else ("LLM_MODEL_ARGS", os.environ.get("LLM_MODEL_ARGS", "").strip())
    if text:
        import json

        try:
            extra = json.loads(text)
        except ValueError:
            extra = None
        if not isinstance(extra, dict):
            raise ValueError(f"{name} must be a JSON object, got {text!r}")
        options.update(extra)
    return options
"#;
const TEXT_HELPER: &str = "def _text(content) -> str:\n    \"\"\"Chat models may return a string or a list of content blocks.\"\"\"\n    if isinstance(content, list):\n        return \"\".join(b.get(\"text\", \"\") if isinstance(b, dict) else str(b) for b in content)\n    return str(content)\n";

/// Tools the given agents use, in registry order.
pub fn tools_for(g: &Graph, nodes: &[&Node]) -> Vec<ToolDef> {
    let used = |name: &str| nodes.iter().any(|n| n.kind.takes_tools() && n.cfg.tools.iter().any(|t| t == name));
    g.tools.iter().filter(|t| used(&t.name)).cloned().collect()
}

/// Heading of a context section: the key in words ("preflight_report" -> "Preflight report"); the agent's
/// own answer key is what it said the last time round.
pub fn context_label(key: &str, own: bool) -> String {
    let words = key.replace('_', " ");
    let mut cs = words.chars();
    let title: String = cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
    if own {
        format!("Your previous {}", words.to_lowercase())
    } else {
        title
    }
}

/// What replaces a tool result that was cleared from the conversation.
const CLEARED_PLACEHOLDER: &str = "[earlier tool output cleared to save context; run the command again if you need it]";

const IMPORTS: [(&str, &str); 35] = [
    ("os.environ", "import os"),
    ("contextvars.", "import contextvars"),
    ("contextlib.", "import contextlib"),
    ("Annotated[Any,", "from typing import Any"),
    ("json.dumps(reply", "import json"),
    ("json.dumps(result[", "import json"),
    ("], json.loads(", "import json"),
    ("re.sub(", "import re"),
    ("fnmatch.", "import fnmatch"),
    ("re.match(", "import re"),
    ("re.search(", "import re"),
    ("operator.", "import operator"),
    ("lru_cache", "from functools import lru_cache"),
    ("Annotated[", "from typing import Annotated"),
    ("create_agent(", "from langchain.agents import create_agent"),
    ("ContextEditingMiddleware(", "from langchain.agents.middleware import ClearToolUsesEdit, ContextEditingMiddleware"),
    ("init_chat_model(", "from langchain.chat_models import init_chat_model"),
    ("AIMessage(", "from langchain_core.messages import AIMessage"),
    ("AnyMessage", "from langchain_core.messages import AnyMessage"),
    ("HumanMessage(", "from langchain_core.messages import HumanMessage"),
    ("SystemMessage(", "from langchain_core.messages import SystemMessage"),
    ("@tool", "from langchain_core.tools import tool"),
    ("InMemorySaver(", "from langgraph.checkpoint.memory import InMemorySaver"),
    ("add_messages", "from langgraph.graph.message import add_messages"),
    ("interrupt(", "from langgraph.types import interrupt"),
    ("Send(", "from langgraph.types import Send"),
    ("Command[", "from langgraph.types import Command"),
    ("Literal[", "from typing import Literal"),
    ("RetryPolicy(", "from langgraph.types import RetryPolicy"),
    ("get_stream_writer(", "from langgraph.config import get_stream_writer"),
    ("CachePolicy(", "from langgraph.types import CachePolicy"),
    ("RemoveMessage(", "from langchain_core.messages import RemoveMessage"),
    ("REMOVE_ALL_MESSAGES", "from langgraph.graph.message import REMOVE_ALL_MESSAGES"),
    ("ToolNode(", "from langgraph.prebuilt import ToolNode"),
    ("RemainingSteps", "from langgraph.managed import RemainingSteps"),
];

/// Import lines that `code` needs and `existing` does not already have (sorted, `import x` first).
pub fn imports_for(code: &str, existing: &str) -> BTreeSet<(bool, String)> {
    let mut lines = BTreeSet::new();
    for (needle, line) in IMPORTS {
        if code.contains(needle) && !existing.contains(line) {
            lines.insert((line.starts_with("from"), line.to_string()));
        }
    }
    lines
}

/// The limit a run takes from the environment when the workflow sets none; the same text as in `graphelier_run.py`.
pub const MAX_CONCURRENCY_HELPER: &str = r#"def _max_concurrency():
    """Most tasks of a run at the same time, from GRAPHLR_MAX_CONCURRENCY; None means no limit."""
    raw = os.environ.get("GRAPHLR_MAX_CONCURRENCY", "").strip()
    if not raw:
        return None
    if not raw.isdigit() or int(raw) < 1:
        raise ValueError(f"GRAPHLR_MAX_CONCURRENCY must be a whole number above 0, not {raw!r}")
    return int(raw)
"#;

/// Helper functions (`_fmt`, `_text`) that `code` calls and `existing` does not define.
pub fn helpers_for(code: &str, existing: &str) -> String {
    let mut out = String::new();
    if code.contains("_max_concurrency()") && !existing.contains("def _max_concurrency(") {
        out.push_str(MAX_CONCURRENCY_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_fmt(") && !existing.contains("def _fmt(") {
        out.push_str(FMT_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_with_shared(") || code.contains("_system_messages(")) && !existing.contains("def _with_shared(") {
        out.push_str(SHARED_PROMPT_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_sections(") && !existing.contains("def _sections(") {
        out.push_str(SECTIONS_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_context_edits(") && !existing.contains("def _context_edits(") {
        if !existing.contains("CLEARED_PLACEHOLDER =") {
            out.push_str(&format!("CLEARED_PLACEHOLDER = {}\n\n\n", py_str(CLEARED_PLACEHOLDER)));
        }
        out.push_str(CONTEXT_EDITS_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_ChunkedClearToolUses(") || out.contains("_ChunkedClearToolUses(")) && !existing.contains("class _ChunkedClearToolUses(") {
        out.push_str(CHUNKED_CLEAR_HELPER);
        out.push_str("\n\n");
    }
    let steps = code.contains("_model_step(");
    if steps && !existing.contains("def _model_step(") {
        out.push_str(MODEL_STEP_HELPER);
        out.push_str("\n\n");
    }
    let loop_tools = code.contains("_loop_tools(");
    if loop_tools && !existing.contains("def _loop_tools(") {
        // `_turn_start` and `_limit` are written with `_model_step`
        if !steps && !existing.contains("def _model_step(") {
            out.push_str(MODEL_STEP_HELPER);
            out.push_str("\n\n");
        }
        out.push_str(LOOP_TOOLS_HELPER);
        out.push_str("\n\n");
    }
    if code.contains(", _add_messages]") && !existing.contains("def _add_messages(") {
        out.push_str(ADD_MESSAGES_HELPER);
        out.push_str("\n\n");
    }
    if (steps || loop_tools || code.contains("_trim_history(")) && !existing.contains("def _trim_history(") {
        out.push_str(TRIM_HISTORY_HELPER);
        out.push_str("\n\n");
    }
    // routers ask a model too: LLM_PII_TYPES and LLM_BLOCK_PATTERN hold for what they send
    let guarded = code.contains("_guardrails(") || code.contains("_ask_route(");
    if guarded && !existing.contains("def _guardrails(") {
        out.push_str(GUARDRAILS_HELPER);
        out.push_str("\n\n");
    }
    if guarded && !existing.contains("def _guard_value(") {
        out.push_str(GUARD_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_status(") && !existing.contains("def _status(") {
        out.push_str(STATUS_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("return _route(") || code.contains("_ask_route(")) && !existing.contains("def _route(") {
        out.push_str(ROUTE_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("**_env_temperature(") && !existing.contains("def _env_temperature(") {
        out.push_str(ENV_TEMPERATURE_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_answer_format(") && !existing.contains("def _answer_format(") {
        out.push_str(ANSWER_FORMAT_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_state()") || code.contains("_write_state(") || code.contains("_tools_see(") || code.contains("_loop_tools(")) && !existing.contains("def _state(") {
        out.push_str(STATE_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_exceptions([") || code.contains("_on_error(")) && !existing.contains("def _on_error(") {
        out.push_str(RELIABILITY_HELPER);
        out.push_str("\n\n");
    }
    if code.contains(", _bounded(") && !existing.contains("def _bounded(") {
        out.push_str(BOUNDED_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("= _sync_also(") && !existing.contains("def _sync_also(") {
        out.push_str(SYNC_ALSO_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_subgraph_call(") && !existing.contains("def _subgraph_call(") {
        out.push_str(SUBGRAPH_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_embedded_module(") && !existing.contains("def _embedded_module(") {
        out.push_str(SUBGRAPH_MODULE_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_mcp_tools(") && !existing.contains("def _mcp_tools(") {
        out.push_str(MCP_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_ask_route(") && !existing.contains("def _ask_route(") {
        out.push_str(ASK_ROUTE_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_model_fallback(") && !existing.contains("def _model_fallback(") {
        out.push_str(MODEL_FALLBACK_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_call_limits(") && !existing.contains("def _call_limits(") {
        out.push_str(CALL_LIMITS_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_tool_approval(") && !existing.contains("def _tool_approval(") {
        out.push_str(TOOL_APPROVAL_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_summarization(") && !existing.contains("def _summarization(") {
        out.push_str(SUMMARIZATION_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_handoff(") && !existing.contains("def _handoff(") {
        out.push_str(HANDOFF_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("return _send_each(") && !existing.contains("def _send_each(") {
        out.push_str(SEND_EACH_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("key_func=_cache_key(") && !existing.contains("def _cache_key(") {
        out.push_str(CACHE_KEY_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("cache=_node_cache()") && !existing.contains("def _node_cache(") {
        out.push_str(CACHE_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("checkpointer=_checkpointer(") && !existing.contains("def _checkpointer(") {
        out.push_str(CHECKPOINTER_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_tool_options(") || code.contains("_bind_tools(")) && !existing.contains("def _tool_settings(") {
        out.push_str(TOOL_SETTINGS_HELPER);
        out.push_str("\n\n");
    }
    if code.contains("_llm_options(") && !existing.contains("def _llm_options(") {
        out.push_str(LLM_OPTIONS_HELPER);
        out.push_str("\n\n");
    }
    if (code.contains("_text(") || code.contains("_ask_route(") || code.contains("_model_step(") || code.contains("_loop_tools(")) && !existing.contains("def _text(") {
        out.push_str(TEXT_HELPER);
        out.push_str("\n\n");
    }
    // last: the helpers above call it too (routers, Model nodes, a forced tool choice)
    if (code.contains("_stream_retry(") && !existing.contains("def _stream_retry(")) || (out.contains("_retried(") && !existing.contains("def _retried(")) {
        out.push_str(STREAM_RETRY_HELPER);
        out.push_str("\n\n");
    }
    out
}

/// The imports and helpers `code` needs on top of `existing` (the module it is inserted into;
/// "" for a new module), ready to be placed in front of `code`.
pub fn support_for(code: &str, existing: &str) -> String {
    let helpers = helpers_for(code, existing);
    let all = format!("{code}{helpers}");
    let lines = imports_for(&all, existing);
    let mut out = String::new();
    for (_, l) in &lines {
        out.push_str(l);
        out.push('\n');
    }
    if !lines.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&helpers);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, Kind};
    use egui::pos2;

    fn agent() -> (Graph, crate::model::NodeId) {
        let mut g = Graph::default();
        let id = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        (g, id)
    }

    #[test]
    fn agent_function_uses_create_agent_with_tools_and_history() {
        let (mut g, id) = agent();
        {
            let n = g.node_mut(id).unwrap();
            n.name = "Researcher".into();
            n.cfg.system_prompt = "You are terse.".into();
            n.cfg.tools = vec!["lookup".into()];
            n.cfg.use_history = true;
            n.cfg.temperature = Some(0.2);
            n.cfg.model = "anthropic:claude-sonnet-5-5".into();
        }
        let py = node_def(g.node(id).unwrap(), "State");
        assert!(py.contains("create_agent(\n        init_chat_model(\"anthropic:claude-sonnet-5-5\", temperature=0.2, **_llm_options()),\n        tools=[lookup],"), "{py}");
        assert!(py.contains("*_system_messages(_fmt(\"You are terse.\", state)), *state.get(\"messages\", []), HumanMessage(prompt)"), "{py}");
        assert!(py.contains("\"messages\": _trim_history(state, [*_guard([HumanMessage(prompt)], _guardrails([], \"\", \"\")), AIMessage(reply)], 0)"), "{py}");
        assert!(py.contains("\"\"\"Researcher (AI agent)\"\"\""));
    }

    #[test]
    fn agents_take_their_clearing_settings_from_the_node_or_the_environment() {
        let (mut g, id) = agent();
        g.node_mut(id).unwrap().cfg.tools = vec!["lookup".into()];
        let off = node_def(g.node(id).unwrap(), "State");
        assert!(off.contains("tools=[lookup],\n        middleware=_guardrails([], \"\", \"\")\n        + _summarization(lambda: init_chat_model("), "{off}");
        assert!(off.contains(", 0, 0)\n        + _model_fallback(lambda name: init_chat_model(name, **_llm_options()), [])\n        + _stream_retry()\n        + _context_edits(0, 0)\n        + _call_limits(0, 0) + _tool_options(\"\", None),\n"), "{off}");
        assert!(!off.contains("_tool_approval"), "{off}");
        {
            let c = &mut g.node_mut(id).unwrap().cfg;
            c.keep_tool_results = 6;
            c.clear_after = 15000;
        }
        let on = node_def(g.node(id).unwrap(), "State");
        assert!(on.contains("        + _context_edits(6, 15000)\n        + _call_limits(0, 0) + _tool_options(\"\", None),"), "{on}");
        let support = support_for(&on, "");
        assert!(support.contains("def _context_edits(") && support.contains("class _ChunkedClearToolUses(") && support.contains("CLEARED_PLACEHOLDER = \"[earlier tool output cleared"), "{support}");
        assert!(support.contains("from langchain.agents.middleware import ClearToolUsesEdit, ContextEditingMiddleware"), "{support}");
        assert!(support.contains("LLM_KEEP_TOOL_RESULTS") && support.contains("LLM_CLEAR_AFTER"), "{support}");
        assert!(support.contains("def _summarization(") && support.contains("LLM_SUMMARIZE_AFTER"), "{support}");
        // the node's own numbers, and a structured answer
        {
            let c = &mut g.node_mut(id).unwrap().cfg;
            c.summarize_after = 8000;
            c.summarize_keep = 6;
            c.answer_fields = vec![("score".into(), "int".into(), "1 to 5".into()), ("why".into(), "str".into(), String::new())];
        }
        let s = node_def(g.node(id).unwrap(), "State");
        assert!(s.contains(", 8000, 6)\n"), "{s}");
        // fallback models and approval of tool calls
        {
            let c = &mut g.node_mut(id).unwrap().cfg;
            c.fallback_models = vec!["anthropic:claude-haiku-5-5".into(), "$BACKUP_MODEL|openai:gpt-4o-mini".into()];
            c.approve_tools = vec!["lookup".into()];
        }
        let f = node_def(g.node(id).unwrap(), "State");
        assert!(f.contains("+ _model_fallback(lambda name: init_chat_model(name, **_llm_options()), [\"anthropic:claude-haiku-5-5\", os.environ.get(\"BACKUP_MODEL\", \"openai:gpt-4o-mini\")])"), "{f}");
        assert!(f.contains("+ _context_edits(6, 15000)\n        + _call_limits(0, 0) + _tool_options(\"\", None) + _tool_approval([\"lookup\"]),\n"), "{f}");
        let support = support_for(&f, "");
        assert!(support.contains("def _model_fallback(") && support.contains("def _tool_approval(") && support.contains("LLM_FALLBACK_MODELS"), "{support}");
        let ident = g.node(id).unwrap().ident.clone();
        assert!(s.contains(&format!("response_format=_answer_format(\"{ident}_answer\", [(\"score\", \"int\", \"1 to 5\"), (\"why\", \"str\", \"\")]),")), "{s}");
        assert!(s.contains("    reply = _guard_value(result[\"structured_response\"], _guardrails([], \"\", \"\"))\n"), "{s}");
        assert!(support_for(&s, "").contains("def _answer_format("));
    }

    #[test]
    fn status_in_a_rule_calls_the_status_helper() {
        assert_eq!(py_expr("status(state.test_report) == \"pass\""), "_status(state[\"test_report\"]) == \"pass\"");
        assert_eq!(py_expr("x.status(state.a) or my_status(1)"), "x.status(state[\"a\"]) or my_status(1)");
        let support = support_for("    if _status(state[\"r\"]) == \"pass\":\n", "");
        assert!(support.contains("import re\n") && support.contains("def _status(text) -> str:"), "{support}");
    }

    #[test]
    fn agents_take_earlier_outputs_as_labelled_sections() {
        let (mut g, id) = agent();
        {
            let c = &mut g.node_mut(id).unwrap().cfg;
            c.prompt = "Request:\n{state.request}\n\nNotes:\n{state.notes}".into();
            c.output_key = "dev_summary".into();
            c.context_keys = vec!["preflight_report".into(), "dev_summary".into(), "notes".into()];
        }
        let py = node_def(g.node(id).unwrap(), "State");
        assert!(
            py.contains("prompt += _sections(state, [(\"Preflight report\", \"preflight_report\"), (\"Your previous dev summary\", \"dev_summary\")])"),
            "a key the message already inserts is not added twice: {py}"
        );
        assert!(helpers_for(&py, "").contains("def _sections("));
        assert!(!helpers_for(&py, "def _sections(").contains("_sections"));
        g.node_mut(id).unwrap().cfg.context_keys.clear();
        assert!(!node_def(g.node(id).unwrap(), "State").contains("_sections"));
    }

    #[test]
    fn model_references_read_environment_variables() {
        assert_eq!(model_call("$LLM_MODEL", None, ""), "init_chat_model(os.environ[\"LLM_MODEL\"], **_llm_options())");
        assert_eq!(
            model_call("$LLM_MODEL|openai:gpt-4o", Some(0.0), ""),
            "init_chat_model(os.environ.get(\"LLM_MODEL\", \"openai:gpt-4o\"), temperature=0, **_llm_options())"
        );
        assert!(support_for("x = os.environ[\"A\"]", "").contains("import os\n"));
    }

    #[test]
    fn an_llm_router_takes_its_temperature_from_the_node_else_the_environment() {
        assert_eq!(
            router_model_call("m", None, ""),
            "init_chat_model(\"m\", **_llm_options(), **_env_temperature(\"LLM_ROUTER_TEMPERATURE\"))",
            "no fixed temperature: the variable, else the provider's default"
        );
        assert_eq!(router_model_call("m", None, "low"), "init_chat_model(\"m\", **_llm_options(\"low\"), **_env_temperature(\"LLM_ROUTER_TEMPERATURE\"))");
        assert_eq!(router_model_call("m", Some(0.2), ""), "init_chat_model(\"m\", temperature=0.2, **_llm_options())", "the node's own value wins");
        let g = crate::project::from_json(include_str!("../fixtures/authoring_demo.relay.json")).unwrap().graph;
        let py = crate::export::langgraph_python(&g, "Demo");
        assert!(py.contains("return _ask_route(_") && py.contains("def _ask_route(") && py.contains("def _route(") && py.contains("def _text(") && py.contains("def _env_temperature("), "{py}");
        assert!(py.contains("import re\n") && !py.contains("temperature=0,"), "{py}");
        assert!(!py.contains("label.lower() in reply"), "the substring match is gone");
    }

    #[test]
    fn route_helpers_are_added_only_when_called() {
        let other = "def pick_route(state):\n    return 'a'\n";
        assert!(!helpers_for(other, "").contains("def _route("), "a node named *_route does not pull the helper in");
        assert!(!helpers_for("x = 1", "").contains("def _env_temperature("));
        let code = "    return _route(r, routes, 'x')\nm = init_chat_model('m', **_env_temperature('V'))\n";
        let h = helpers_for(code, "");
        assert!(h.contains(ROUTE_HELPER) && h.contains(ENV_TEMPERATURE_HELPER));
        assert!(!helpers_for(code, h.as_str()).contains("def _route("), "never twice");
    }

    #[test]
    fn temperature_is_omitted_unless_set() {
        assert_eq!(model_call("m", None, ""), "init_chat_model(\"m\", **_llm_options())");
        assert_eq!(model_call("m", Some(0.0), ""), "init_chat_model(\"m\", temperature=0, **_llm_options())");
        assert_eq!(model_call("m", Some(0.75), ""), "init_chat_model(\"m\", temperature=0.75, **_llm_options())");
        assert_eq!(model_call("m", None, "low"), "init_chat_model(\"m\", **_llm_options(\"low\"))");
    }

    #[test]
    fn tool_step_and_update_state_bodies() {
        let mut g = Graph::default();
        let t = g.add_node(Kind::Tool, pos2(0.0, 0.0));
        g.node_mut(t).unwrap().cfg.code = "total = len(state[\"text\"])\n\nreturn {\"n\": total}".into();
        let py = node_def(g.node(t).unwrap(), "State");
        assert!(py.contains("    total = len(state[\"text\"])\n\n    return {\"n\": total}"), "{py}");
        let u = g.add_node(Kind::UpdateState, pos2(0.0, 0.0));
        let py = node_def(g.node(u).unwrap(), "State");
        assert!(py.contains("return {\"counter\": state[\"counter\"] + 1}"), "{py}");
        g.node_mut(t).unwrap().cfg.code = "  ".into();
        assert!(node_def(g.node(t).unwrap(), "State").contains("    return {}"));
    }

    #[test]
    fn human_node_interrupts() {
        let mut g = Graph::default();
        let h = g.add_node(Kind::Human, pos2(0.0, 0.0));
        let py = node_def(g.node(h).unwrap(), "State");
        assert!(py.contains("answer = interrupt(_fmt(\"Please review and reply.\", state))"), "{py}");
        assert!(py.contains("return {\"human_input_1_answer\": answer}"), "{py}");
    }

    #[test]
    fn llm_router_lists_routes_and_falls_back_to_default() {
        let mut g = Graph::default();
        let c = g.add_node(Kind::Conditional, pos2(0.0, 0.0));
        let n = g.node_mut(c).unwrap();
        n.cfg.llm_router = true;
        n.rules[0].name = "billing".into();
        n.rules[0].expr = Some("invoices and payments".into());
        let py = router_def("route", "State", g.node(c).unwrap());
        assert!(py.contains("(\"billing\", \"invoices and payments\")"), "{py}");
        assert!(py.contains("(\"default\", \"anything else\")"), "{py}");
        assert!(py.contains("return _ask_route(_route_llm(), _fmt(\"Pick the best route for this input:\\n{state.input}\", state), routes, \"route\")\n"), "the fallback is _route's, with a note: {py}");
        let n = g.node_mut(c).unwrap();
        n.cfg.router_instruction = "Reply with one word from: {routes}".into();
        n.cfg.router_structured = true;
        let py = router_def("route", "State", g.node(c).unwrap());
        assert!(py.contains(", routes, \"route\", instruction=\"Reply with one word from: {routes}\", structured=True)"), "{py}");
    }

    #[test]
    fn support_only_adds_what_is_missing() {
        let code = "def f(state):\n    p = _fmt(\"x\", state)\n    return HumanMessage(p)\n";
        let s = support_for(code, "");
        assert!(s.contains("import re\n") && s.contains("from langchain_core.messages import HumanMessage\n"), "{s}");
        assert!(s.contains("def _fmt("));
        let again = support_for(code, &s);
        assert!(again.trim().is_empty(), "{again}");
    }

    #[test]
    fn tool_def_is_a_langchain_tool() {
        let t = ToolDef {
            name: "add".into(),
            description: "Add two numbers".into(),
            params: "a: int, b: int".into(),
            returns: "int".into(),
            code: "return a + b".into(),
            origin: None,
            ..Default::default()
        };
        assert_eq!(tool_def(&t), "@tool\ndef add(a: int, b: int) -> int:\n    \"\"\"Add two numbers\"\"\"\n    return a + b\n");
    }
}
