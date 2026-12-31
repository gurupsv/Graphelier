//! Saving and loading a workflow as a `*.graphelier.json` project file.
//!
//! The file holds everything Graphelier edits: nodes (with their configuration), edges, the state
//! schema, tools and settings. Python code is generated from it on Export / Run; the project file
//! is the source of truth for graphs built in Graphelier.

use egui::pos2;

use crate::env;
use crate::json::{self, num, obj, string, Value};
use crate::model::{Edge, EdgeKind, Graph, Kind, Node, NodeCfg, Rule, Settings, ToolDef};

pub const FORMAT: &str = "graphelier-workflow";
pub const VERSION: u32 = 1;

pub struct Loaded {
    pub graph: Graph,
    pub name: String,
    pub workspace: Option<String>,
    pub warnings: Vec<String>,
}

pub(crate) fn edge_kind_key(k: EdgeKind) -> &'static str {
    match k {
        EdgeKind::Static => "static",
        EdgeKind::Join => "join",
        EdgeKind::Dynamic => "dynamic",
    }
}

pub(crate) fn cfg_json(c: &NodeCfg) -> Value {
    obj(vec![
        ("model", string(&c.model)),
        ("system_prompt", string(&c.system_prompt)),
        ("shared_prompt", Value::Bool(c.shared_prompt)),
        ("prompt", string(&c.prompt)),
        ("temperature", c.temperature.map_or(Value::Null, |t| num(t as f64))),
        ("reasoning", string(&c.reasoning)),
        ("tools", Value::Arr(c.tools.iter().map(|t| string(t)).collect())),
        ("output_key", string(&c.output_key)),
        ("use_history", Value::Bool(c.use_history)),
        ("resume", Value::Bool(c.resume)),
        ("context_keys", Value::Arr(c.context_keys.iter().map(|k| string(k)).collect())),
        ("keep_tool_results", num(c.keep_tool_results)),
        ("clear_after", num(c.clear_after)),
        (
            "answer_fields",
            Value::Arr(c.answer_fields.iter().map(|(n, t, d)| obj(vec![("name", string(n)), ("type", string(t)), ("description", string(d))])).collect()),
        ),
        ("summarize_after", num(c.summarize_after)),
        ("summarize_keep", num(c.summarize_keep)),
        ("keep_history", num(c.keep_history)),
        ("keep_history_tokens", num(c.keep_history_tokens)),
        ("pii_types", Value::Arr(c.pii_types.iter().map(|m| string(m)).collect())),
        ("pii_strategy", string(&c.pii_strategy)),
        ("block_pattern", string(&c.block_pattern)),
        ("fallback_models", Value::Arr(c.fallback_models.iter().map(|m| string(m)).collect())),
        ("approve_tools", Value::Arr(c.approve_tools.iter().map(|t| string(t)).collect())),
        ("max_model_calls", num(c.max_model_calls)),
        ("max_tool_calls", num(c.max_tool_calls)),
        ("llm_timeout", Value::Num(c.llm_timeout as f64)),
        ("llm_max_retries", c.llm_max_retries.map_or(Value::Null, |r| Value::Num(r as f64))),
        ("max_tokens", num(c.max_tokens)),
        ("top_p", c.top_p.map_or(Value::Null, |p| Value::Num(p as f64))),
        ("seed", c.seed.map_or(Value::Null, |s| Value::Num(s as f64))),
        ("tool_choice", string(&c.tool_choice)),
        ("parallel_tool_calls", c.parallel_tool_calls.map_or(Value::Null, Value::Bool)),
        ("model_args", string(&c.model_args)),
        ("code", string(&c.code)),
        (
            "updates",
            Value::Arr(c.updates.iter().map(|(k, e)| obj(vec![("key", string(k)), ("expr", string(e))])).collect()),
        ),
        ("llm_router", Value::Bool(c.llm_router)),
        ("router_model", string(&c.router_model)),
        ("router_prompt", string(&c.router_prompt)),
        ("router_instruction", string(&c.router_instruction)),
        ("router_structured", Value::Bool(c.router_structured)),
        ("router_multi", Value::Bool(c.router_multi)),
        ("router_send", string(&c.router_send)),
        ("map_payload", string(&c.map_payload)),
        ("goto_code", Value::Bool(c.goto_code)),
        ("map_over", string(&c.map_over)),
        ("map_as", string(&c.map_as)),
        ("handoffs", Value::Arr(c.handoffs.iter().map(|h| string(h)).collect())),
        ("subagents", Value::Arr(c.subagents.iter().map(|s| string(s)).collect())),
        ("ask_description", string(&c.ask_description)),
        ("question", string(&c.question)),
        ("answer_key", string(&c.answer_key)),
        ("subgraph", string(&c.subgraph)),
        ("subgraph_inputs", pairs(&c.subgraph_inputs, "subgraph", "from")),
        ("subgraph_outputs", pairs(&c.subgraph_outputs, "into", "subgraph")),
        ("retry", num(c.retry)),
        ("retry_initial", num(c.retry_initial)),
        ("retry_backoff", num(c.retry_backoff)),
        ("retry_max_interval", num(c.retry_max_interval)),
        ("retry_no_jitter", Value::Bool(c.retry_no_jitter)),
        ("retry_on", Value::Arr(c.retry_on.iter().map(|e| string(e)).collect())),
        ("cache", Value::Bool(c.cache)),
        ("cache_ttl", num(c.cache_ttl)),
        ("defer", Value::Bool(c.defer)),
        ("code_async", Value::Bool(c.code_async)),
        ("timeout", num(c.timeout)),
        ("on_error", string(&c.on_error)),
        ("error_key", string(&c.error_key)),
        ("pause_before", Value::Bool(c.pause_before)),
        ("pause_after", Value::Bool(c.pause_after)),
        ("notes", string(&c.notes)),
    ])
}

pub(crate) fn cfg_from(v: &Value) -> NodeCfg {
    let d = NodeCfg::default();
    let s = |k: &str, dflt: &str| v.get(k).and_then(Value::str).map_or_else(|| dflt.to_string(), str::to_string);
    NodeCfg {
        model: s("model", &d.model),
        system_prompt: s("system_prompt", ""),
        shared_prompt: v.get("shared_prompt") != Some(&Value::Bool(false)),
        prompt: s("prompt", &d.prompt),
        temperature: v.get("temperature").and_then(Value::num).map(|t| t as f32),
        reasoning: s("reasoning", ""),
        tools: v.get("tools").map_or(&[][..], Value::arr).iter().filter_map(|t| t.str().map(str::to_string)).collect(),
        output_key: s("output_key", ""),
        use_history: v.b("use_history"),
        resume: v.b("resume"),
        context_keys: v.get("context_keys").map_or(&[][..], Value::arr).iter().filter_map(|k| k.str().map(str::to_string)).collect(),
        keep_tool_results: v.f("keep_tool_results", 0.0).clamp(0.0, 200.0) as u32,
        clear_after: v.f("clear_after", 0.0).clamp(0.0, 1_000_000.0) as u32,
        answer_fields: v.get("answer_fields").map_or(&[][..], Value::arr).iter().map(|f| (f.s("name"), f.s("type"), f.s("description"))).collect(),
        summarize_after: v.f("summarize_after", 0.0).clamp(0.0, 10_000_000.0) as u32,
        summarize_keep: v.f("summarize_keep", 0.0).clamp(0.0, 10_000.0) as u32,
        keep_history: v.f("keep_history", 0.0).clamp(0.0, 10_000.0) as u32,
        keep_history_tokens: v.f("keep_history_tokens", 0.0).clamp(0.0, 10_000_000.0) as u32,
        pii_types: v.get("pii_types").map_or(&[][..], Value::arr).iter().filter_map(|m| m.str().map(str::to_string)).collect(),
        pii_strategy: v.s("pii_strategy").to_string(),
        block_pattern: v.s("block_pattern").to_string(),
        fallback_models: v.get("fallback_models").map_or(&[][..], Value::arr).iter().filter_map(|m| m.str().map(str::to_string)).collect(),
        max_model_calls: v.f("max_model_calls", 0.0).clamp(0.0, 100_000.0) as u32,
        max_tool_calls: v.f("max_tool_calls", 0.0).clamp(0.0, 100_000.0) as u32,
        llm_timeout: v.f("llm_timeout", 0.0).clamp(0.0, 86_400.0) as f32,
        llm_max_retries: v.get("llm_max_retries").and_then(Value::num).map(|r| r.clamp(0.0, 100.0) as u32),
        max_tokens: v.f("max_tokens", 0.0).clamp(0.0, 10_000_000.0) as u32,
        top_p: v.get("top_p").and_then(Value::num).map(|p| p as f32),
        seed: v.get("seed").and_then(Value::num).filter(|s| *s >= 0.0).map(|s| s.min(9.0e15) as u64),
        tool_choice: s("tool_choice", ""),
        parallel_tool_calls: v.get("parallel_tool_calls").and_then(Value::bool),
        model_args: s("model_args", ""),
        approve_tools: v.get("approve_tools").map_or(&[][..], Value::arr).iter().filter_map(|t| t.str().map(str::to_string)).collect(),
        code: s("code", ""),
        updates: v.get("updates").map_or(&[][..], Value::arr).iter().map(|u| (u.s("key"), u.s("expr"))).collect(),
        llm_router: v.b("llm_router"),
        router_model: s("router_model", &d.router_model),
        router_prompt: s("router_prompt", &d.router_prompt),
        router_instruction: s("router_instruction", &d.router_instruction),
        router_structured: v.get("router_structured").and_then(Value::bool).unwrap_or(false),
        router_multi: v.get("router_multi").and_then(Value::bool).unwrap_or(false),
        router_send: s("router_send", ""),
        map_payload: s("map_payload", ""),
        goto_code: v.get("goto_code").and_then(Value::bool).unwrap_or(false),
        map_over: s("map_over", ""),
        map_as: s("map_as", &d.map_as),
        handoffs: v.get("handoffs").map_or(&[][..], Value::arr).iter().filter_map(|h| h.str().map(str::to_string)).collect(),
        subagents: v.get("subagents").map_or(&[][..], Value::arr).iter().filter_map(|a| a.str().map(str::to_string)).collect(),
        ask_description: s("ask_description", ""),
        question: s("question", &d.question),
        answer_key: s("answer_key", ""),
        subgraph: s("subgraph", ""),
        subgraph_inputs: pairs_from(v.get("subgraph_inputs"), "subgraph", "from"),
        subgraph_outputs: pairs_from(v.get("subgraph_outputs"), "into", "subgraph"),
        retry: v.f("retry", 0.0).clamp(0.0, 50.0) as u32,
        retry_initial: v.f("retry_initial", 0.0).clamp(0.0, 3600.0),
        retry_backoff: v.f("retry_backoff", 0.0).clamp(0.0, 100.0),
        retry_max_interval: v.f("retry_max_interval", 0.0).clamp(0.0, 86400.0),
        retry_no_jitter: v.b("retry_no_jitter"),
        retry_on: v.get("retry_on").map_or(&[][..], Value::arr).iter().filter_map(|e| e.str().map(str::to_string)).collect(),
        cache: v.b("cache"),
        cache_ttl: v.f("cache_ttl", 0.0).clamp(0.0, 31_536_000.0) as u32,
        defer: v.b("defer"),
        code_async: v.b("code_async"),
        timeout: v.f("timeout", 0.0).clamp(0.0, 86400.0),
        on_error: s("on_error", ""),
        error_key: s("error_key", ""),
        pause_before: v.b("pause_before"),
        pause_after: v.b("pause_after"),
        notes: s("notes", ""),
    }
}

pub fn to_json(g: &Graph, name: &str, workspace: &str) -> String {
    let nodes = g
        .nodes
        .iter()
        .map(|n| {
            obj(vec![
                ("id", num(n.id)),
                ("kind", string(n.kind.key())),
                ("name", string(&n.name)),
                ("ident", string(&n.ident)),
                ("x", num(n.pos.x as f64)),
                ("y", num(n.pos.y as f64)),
                (
                    "rules",
                    Value::Arr(
                        n.rules
                            .iter()
                            .map(|r| obj(vec![("name", string(&r.name)), ("expr", r.expr.as_deref().map_or(Value::Null, string))]))
                            .collect(),
                    ),
                ),
                ("cfg", cfg_json(&n.cfg)),
            ])
        })
        .collect();
    let edges = g
        .edges
        .iter()
        .map(|e| {
            obj(vec![
                ("from", num(e.from)),
                ("port", num(e.port as f64)),
                ("to", num(e.to)),
                ("to_port", num(e.to_port as f64)),
                ("kind", string(edge_kind_key(e.kind))),
            ])
        })
        .collect();
    let mut v = obj(vec![
        ("format", string(FORMAT)),
        ("version", num(VERSION)),
        ("name", string(name)),
        ("workspace", string(workspace)),
        (
            "settings",
            obj(vec![
                ("checkpointer", Value::Bool(g.settings.checkpointer)),
                ("recursion_limit", num(g.settings.recursion_limit)),
                ("description", string(&g.settings.description)),
                ("default_model", string(&g.settings.default_model)),
            ]
            .into_iter()
            .chain((g.settings.max_concurrency > 0).then(|| ("max_concurrency", num(g.settings.max_concurrency))))
            .chain(g.settings.package_tools.then(|| ("tool_source", string("package"))))
            .chain(g.settings.left_to_right.then(|| ("layout", string("left-to-right"))))
            .chain((!g.settings.version.trim().is_empty()).then(|| ("version", string(g.settings.version.trim()))))
            .chain((!g.settings.chat_input.is_empty()).then(|| ("chat_input", string(&g.settings.chat_input))))
            .chain((!g.settings.chat_output.is_empty()).then(|| ("chat_output", string(&g.settings.chat_output))))
            .chain((!g.settings.chat_memory.is_empty()).then(|| ("chat_memory", string(&g.settings.chat_memory))))
            .chain((!g.settings.shared_prompt_file.is_empty()).then(|| ("shared_prompt_file", string(&g.settings.shared_prompt_file))))
            .chain((!g.settings.shared_prompt.is_empty()).then(|| ("shared_prompt", string(&g.settings.shared_prompt))))
            .collect()),
        ),
        // Secret values stay out of the project file: only their names are saved.
        ("env", env::to_json(&g.env, false)),
        ("state", Value::Arr(g.state_fields.iter().map(|(k, t)| obj(vec![("name", string(k)), ("type", string(t))])).collect())),
        (
            "tools",
            Value::Arr(
                g.tools
                    .iter()
                    .map(|t| {
                        let mut e = vec![
                            ("name", string(&t.name)),
                            ("description", string(&t.description)),
                            ("params", string(&t.params)),
                            ("returns", string(&t.returns)),
                            ("code", string(&t.code)),
                        ];
                        if let Some(o) = &t.origin {
                            e.push(("origin", crate::toollib::origin_to_json(o)));
                        }
                        e.extend(crate::toollib::options_to_json(t));
                        obj(e)
                    })
                    .collect(),
            ),
        ),
        ("nodes", Value::Arr(nodes)),
        ("edges", Value::Arr(edges)),
    ]);
    crate::mcp::put(&mut v, &g.mcp_servers);
    json::to_string_pretty(&v)
}

pub fn from_json(text: &str) -> Result<Loaded, String> {
    let v = json::parse(text).map_err(|e| format!("not valid JSON ({e})"))?;
    if !crate::brand::is_format(&v.s("format"), "workflow") {
        return Err(format!("not a Graphelier workflow file (expected \"format\": \"{FORMAT}\")"));
    }
    let version = v.f("version", 0.0) as u32;
    if version == 0 || version > VERSION {
        return Err(format!("unsupported project version {version} (this build reads version {VERSION})"));
    }
    let mut g = Graph::default();
    let mut warnings = vec![];
    if let Some(s) = v.get("settings") {
        let d = Settings::default();
        g.settings = Settings {
            checkpointer: s.b("checkpointer"),
            recursion_limit: s.f("recursion_limit", d.recursion_limit as f64).clamp(1.0, 10_000.0) as u32,
            max_concurrency: s.f("max_concurrency", 0.0).clamp(0.0, 10_000.0) as u32,
            description: s.s("description"),
            default_model: s.get("default_model").and_then(Value::str).map_or(d.default_model, str::to_string),
            package_tools: s.s("tool_source") == "package",
            left_to_right: s.s("layout") == "left-to-right",
            version: s.s("version"),
            chat_input: s.s("chat_input"),
            chat_output: s.s("chat_output"),
            chat_memory: s.s("chat_memory"),
            shared_prompt_file: s.s("shared_prompt_file"),
            shared_prompt: s.s("shared_prompt"),
        };
    }
    g.env = env::from_json(v.get("env"));
    g.mcp_servers = crate::mcp::list_from_json(v.get("mcp_servers"));
    g.state_fields = v.get("state").map_or(&[][..], Value::arr).iter().map(|f| (f.s("name"), f.s("type"))).filter(|(k, _)| !k.is_empty()).collect();
    g.tools = v
        .get("tools")
        .map_or(&[][..], Value::arr)
        .iter()
        .map(|t| {
            let mut d = ToolDef {
                name: t.s("name"),
                description: t.s("description"),
                params: t.s("params"),
                returns: t.s("returns"),
                code: t.s("code"),
                origin: crate::toollib::origin_from_json(t.get("origin")),
                ..Default::default()
            };
            crate::toollib::options_from_json(t, &mut d);
            d
        })
        .collect();
    crate::tooltpl::adopt(&mut g.tools);
    for n in v.get("nodes").map_or(&[][..], Value::arr) {
        let kind_key = n.s("kind");
        let Some(kind) = Kind::from_key(&kind_key) else {
            return Err(format!("unknown node kind “{kind_key}”"));
        };
        let id = n.f("id", 0.0) as u32;
        if id == 0 || g.node(id).is_some() {
            return Err(format!("node “{}” has a missing or duplicate id", n.s("name")));
        }
        let rules = n
            .get("rules")
            .map_or(&[][..], Value::arr)
            .iter()
            .map(|r| Rule { name: r.s("name"), expr: r.get("expr").and_then(Value::str).map(str::to_string) })
            .collect();
        g.restore_node(Node {
            id,
            kind,
            name: n.s("name"),
            ident: n.s("ident"),
            pos: pos2(n.f("x", 0.0) as f32, n.f("y", 0.0) as f32),
            rules,
            cfg: n.get("cfg").map(cfg_from).unwrap_or_default(),
        });
    }
    for e in v.get("edges").map_or(&[][..], Value::arr) {
        let kind = match e.s("kind").as_str() {
            "join" => EdgeKind::Join,
            "dynamic" => EdgeKind::Dynamic,
            _ => EdgeKind::Static,
        };
        let edge = Edge {
            from: e.f("from", 0.0) as u32,
            port: e.f("port", 0.0) as usize,
            to: e.f("to", 0.0) as u32,
            to_port: e.f("to_port", 0.0) as usize,
            kind,
        };
        if g.out_port(edge.from, edge.port).is_some() && g.in_port(edge.to, edge.to_port).is_some() {
            g.edges.push(edge);
        } else {
            warnings.push(format!("skipped an edge that points at a missing node or port ({} -> {})", edge.from, edge.to));
        }
    }
    let workspace = Some(v.s("workspace")).filter(|w| !w.is_empty());
    let name = Some(v.s("name")).filter(|w| !w.is_empty()).unwrap_or_else(|| "Untitled workflow".into());
    warnings.extend(g.tools.iter().filter_map(ToolDef::outdated_warning));
    Ok(Loaded { graph: g, name, workspace, warnings })
}


/// A subgraph mapping as `[{first: key, second: key}]`: inputs are `{"subgraph", "from"}` (the subgraph's key, filled
/// from this workflow's key), outputs `{"into", "subgraph"}` (this workflow's key, taken from the subgraph's key).
fn pairs(v: &[(String, String)], first: &str, second: &str) -> Value {
    Value::Arr(v.iter().map(|(a, b)| obj(vec![(first, string(a)), (second, string(b))])).collect())
}

fn pairs_from(v: Option<&Value>, first: &str, second: &str) -> Vec<(String, String)> {
    v.map_or(&[][..], Value::arr).iter().map(|p| (p.s(first), p.s(second))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, Kind};

    #[test]
    fn a_saved_copy_of_an_old_fetch_url_preset_is_reported_when_opened() {
        let mut g = Graph::default();
        g.add_tool_preset("Fetch a URL");
        assert!(from_json(&to_json(&g, "w", "")).unwrap().warnings.is_empty());
        g.tools[0].code = "import urllib.request\n\nwith urllib.request.urlopen(url, timeout=10) as response:\n    return response.read(4000).decode(\"utf-8\", \"replace\")".into();
        let w = from_json(&to_json(&g, "w", "")).unwrap().warnings;
        assert!(w.len() == 1 && w[0].contains("older, unsafe version"), "{w:?}");
    }

    #[test]
    fn a_saved_copy_of_the_old_calculator_preset_is_reported_when_opened() {
        let mut g = Graph::default();
        g.add_tool_preset("Blank tool"); // the preset is gone; saved copies remain
        g.tools[0].code = "import ast\nimport operator as op\n\nops = {ast.Add: op.add, ast.Sub: op.sub, ast.Mult: op.mul, ast.Div: op.truediv, ast.Pow: op.pow, ast.USub: op.neg}\n\n\ndef ev(node):\n    if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):\n        return node.value\n    if isinstance(node, ast.BinOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.left), ev(node.right))\n    if isinstance(node, ast.UnaryOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.operand))\n    raise ValueError(\"unsupported expression\")\n\n\nreturn str(ev(ast.parse(expression, mode=\"eval\").body))".into();
        let w = from_json(&to_json(&g, "w", "")).unwrap().warnings;
        assert!(w.len() == 1 && w[0].contains("older, unsafe version of “Calculator”"), "{w:?}");
        g.tools[0].code.push_str("\n# edited");
        assert!(from_json(&to_json(&g, "w", "")).unwrap().warnings.is_empty(), "an edited copy is the user's own code");
    }

    fn rich_graph() -> Graph {
        let mut g = Graph::sample();
        let agent = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        {
            let c = &mut g.node_mut(agent).unwrap().cfg;
            c.system_prompt = "Be \"brief\".\nUse bullet points.".into();
            c.tools = vec!["lookup".into()];
            c.temperature = Some(0.3);
            c.use_history = true;
            c.context_keys = vec!["priority".into(), "summary".into()];
            c.keep_tool_results = 6;
            c.keep_history_tokens = 900;
            c.clear_after = 30_000;
            c.retry = 3;
            c.pause_before = true;
        }
        g.tools.push(ToolDef {
            name: "lookup".into(),
            description: "Find a thing".into(),
            params: "q: str".into(),
            returns: "str".into(),
            code: "return q.upper()".into(),
            origin: Some(crate::model::ToolOrigin { library: "lookup".into(), version: 3, hash: "00ff00ff00ff00ff".into() }),
            ..Default::default()
        });
        g.state_fields.push(("topic".into(), "str".into()));
        g.settings = Settings { checkpointer: true, recursion_limit: 40, max_concurrency: 3, description: "demo".into(), default_model: "$LLM_MODEL".into(), package_tools: true, left_to_right: true, version: "1.2.0".into(), chat_input: "topic".into(), chat_output: "topic".into(), chat_memory: "messages".into(), shared_prompt_file: "AGENTS.md".into(), shared_prompt: "Be brief.\nUse tabs.".into() };
        g.env = vec![env::EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false), env::EnvVar::new("OPENAI_API_KEY", "sk-secret", true)];
        g
    }

    #[test]
    fn project_round_trips_everything() {
        let g = rich_graph();
        let text = to_json(&g, "My flow", "Team A");
        let back = from_json(&text).unwrap();
        assert_eq!(back.name, "My flow");
        assert_eq!(back.workspace.as_deref(), Some("Team A"));
        assert!(back.warnings.is_empty());
        let b = back.graph;
        assert_eq!(b.nodes.len(), g.nodes.len());
        assert_eq!(b.edges, g.edges);
        assert_eq!(b.tools, g.tools);
        assert_eq!(b.state_fields, g.state_fields);
        assert_eq!(b.settings, g.settings);
        // the secret's value is not in the file; everything else is
        assert!(!text.contains("sk-secret"), "{text}");
        assert_eq!(b.env, vec![env::EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false), env::EnvVar::new("OPENAI_API_KEY", "", true)]);
        for (x, y) in g.nodes.iter().zip(&b.nodes) {
            assert_eq!((x.id, x.kind, &x.name, &x.ident, x.pos), (y.id, y.kind, &y.name, &y.ident, y.pos));
            assert_eq!(x.rules, y.rules);
            assert_eq!(x.cfg, y.cfg);
        }
        // the generated code is identical, so a saved project exports the same module
        assert_eq!(crate::export::langgraph_python(&g, "My flow"), crate::export::langgraph_python(&b, "My flow"));
    }

    #[test]
    fn ids_stay_unique_after_loading() {
        let g = rich_graph();
        let mut b = from_json(&to_json(&g, "x", "y")).unwrap().graph;
        let max = b.nodes.iter().map(|n| n.id).max().unwrap();
        let new = b.add_node(Kind::Tool, pos2(0.0, 0.0));
        assert!(new > max);
    }

    #[test]
    fn rejects_foreign_or_broken_files() {
        assert!(from_json("{").is_err());
        assert!(from_json("{\"format\": \"other\", \"version\": 1}").err().unwrap().contains("not a Graphelier workflow"));
        assert!(from_json("{\"format\": \"relay-workflow\", \"version\": 99}").err().unwrap().contains("unsupported"));
        let bad_kind = "{\"format\":\"relay-workflow\",\"version\":1,\"nodes\":[{\"id\":1,\"kind\":\"banana\"}]}";
        assert!(from_json(bad_kind).err().unwrap().contains("banana"));
    }

    #[test]
    fn dangling_edges_are_skipped_with_a_warning() {
        let text = "{\"format\":\"relay-workflow\",\"version\":1,\"nodes\":[{\"id\":1,\"kind\":\"start\",\"name\":\"Start\",\"ident\":\"__start__\"}],\"edges\":[{\"from\":1,\"port\":0,\"to\":9,\"to_port\":0}]}";
        let l = from_json(text).unwrap();
        assert!(l.graph.edges.is_empty());
        assert_eq!(l.warnings.len(), 1);
    }

    #[test]
    fn the_dev_pipeline_workflow_loads_is_valid_and_has_the_requested_shape() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert!(l.graph.issues().is_empty(), "{:?}", l.graph.issues());
        let name = |id| l.graph.node(id).map(|n| n.name.clone()).unwrap_or_default();
        let mut edges: Vec<String> = l.graph.edges.iter().map(|e| format!("{} -> {}", name(e.from), name(e.to))).collect();
        edges.sort();
        assert_eq!(
            edges,
            [
                "Collect diff -> Reviewer",
                "Collect diff for tester -> Tester",
                "Count review round -> Developer",
                "Count test round -> Developer",
                "Developer -> Collect diff for tester",
                "Finalizer -> End",
                "Mark rejected -> Finalizer",
                "Mark tests unresolved -> Finalizer",
                "Mark unresolved -> Finalizer",
                "Preflight -> Request valid?",
                "Request valid? -> Developer",
                "Request valid? -> Mark rejected",
                "Review verdict -> Count review round",
                "Review verdict -> Finalizer",
                "Review verdict -> Mark unresolved",
                "Reviewer -> Review verdict",
                "Start -> Preflight",
                "Tester -> Tests clean?",
                "Tests clean? -> Collect diff",
                "Tests clean? -> Count test round",
                "Tests clean? -> Mark tests unresolved",
            ]
        );
    }

    /// A tester and a developer that disagree once ran until the step limit, which ends a run with an error instead of a
    /// verdict. Both loops now count their rounds and stop after three, as the review loop already did.
    #[test]
    fn the_dev_pipeline_stops_the_test_loop_after_three_rounds() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        let g = &l.graph;
        assert!(g.state_fields.iter().any(|s| s.0 == "test_round"), "the round counter is in the state");
        let clean = g.node(6).expect("tests clean");
        let exprs: Vec<&str> = clean.rules.iter().map(|r| r.expr.as_deref().unwrap_or("default")).collect();
        assert_eq!(exprs, ["status(state.test_report) in (\"pass\", \"pass_needs_seam\")", "state.test_round >= 3", "default"], "pass, then out of rounds, then back to the developer");
        let counts = g.node(16).expect("count test round");
        assert_eq!(counts.kind, Kind::UpdateState);
        assert_eq!(counts.cfg.updates[0], ("test_round".to_string(), "state.test_round + 1".to_string()));
        // the step limit covers the worst case of both capped loops (about 97 steps), so a stuck run still gets a verdict
        assert!(g.settings.recursion_limit >= 100, "{}", g.settings.recursion_limit);
    }

    /// What an agent has already seen is not sent again: every token in its conversation is paid for on each later call.
    #[test]
    fn the_dev_pipeline_does_not_send_old_text_again() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        let var = l.graph.env.iter().find(|v| v.name == "LLM_CLEAR_TOOL_INPUTS").expect("old edits are cleared too");
        assert_eq!((var.value.as_str(), var.optional), ("1", true));
        let node = |ident: &str| l.graph.nodes.iter().find(|n| n.ident == ident).expect("the node");
        assert!(node("tester").cfg.resume, "the tester keeps its conversation, so later rounds need only the new changes");
        assert!(!node("collect_diff_for_tester").cfg.code.contains("The whole change"));
        // the reviewer starts afresh each round and needs all of it
        assert!(!node("reviewer").cfg.resume && node("collect_diff").cfg.code.contains("The whole change"));
    }

    /// A test that waited for itself once held a run for 15 minutes, because the agent had asked for that long.
    #[test]
    fn the_dev_pipeline_limits_how_long_tests_may_hang() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        let var = |name: &str| l.graph.env.iter().find(|v| v.name == name).map(|v| (v.value.as_str(), v.optional));
        assert_eq!(var("RELAY_SHELL_TEST_TIMEOUT"), Some(("120", true)));
        assert_eq!(var("RELAY_SHELL_MAX_TIMEOUT"), Some(("300", true)));
    }

    /// A tester once made 66 model calls in a row that only searched, repeating the same sentence, until its call limit.
    #[test]
    fn the_dev_pipeline_stops_agents_that_only_keep_reading() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        let var = l.graph.env.iter().find(|v| v.name == "LLM_MAX_LOOKUPS").expect("the limit is set");
        assert_eq!((var.value.as_str(), var.optional), ("25", true));
        // with 20 kept results the developer read more than half of its lines twice
        let developer = l.graph.nodes.iter().find(|n| n.ident == "developer").expect("the node");
        assert_eq!(developer.cfg.keep_tool_results, 30);
    }

    /// Both agents that write tests get one passing before they write the rest: a run once spent half an hour on 17 tests
    /// written at once on a setup that could not show the change they asserted.
    #[test]
    fn the_dev_pipeline_writes_one_test_before_the_others() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        for ident in ["developer", "tester"] {
            let n = l.graph.nodes.iter().find(|n| n.ident == ident).expect("the node");
            let p = &n.cfg.system_prompt;
            assert!(p.contains("Write ONE") && p.contains("test first") && p.contains("Only then add the others"), "{ident}");
            assert!(p.contains("This starts again with every new test file and every new fixture"), "{ident}");
        }
    }

    /// A run was once approved with a fix that still showed the user the old result: it relied on how the operating system
    /// answers a call, the developer doubted that and wrote tests around it, and nobody had to say it was unchecked. Each
    /// step now reports such behaviour under one heading, in words that fit any platform and project.
    #[test]
    fn the_dev_pipeline_asks_for_proof_of_behaviour_outside_the_repository() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        for ident in ["developer", "tester", "reviewer", "finalizer"] {
            let p = &l.graph.nodes.iter().find(|n| n.ident == ident).expect("the node").cfg.system_prompt;
            assert!(p.contains("OUTSIDE BEHAVIOUR") && p.contains("NOT CHECKED"), "{ident}");
            if ident != "finalizer" {
                assert!(p.contains("an operating system, runtime, framework, library, database, browser, device or service"), "{ident}");
            }
            for name in ["macOS", "Windows", "Linux", "Swift", "Xcode"] {
                assert!(!p.contains(name), "{ident}: the prompt names {name}, so it no longer fits every project");
            }
        }
        // an experiment once swapped a file the call never reads, "proved" a limit that does not exist and wrote it into
        // the docs: its control was another call, which could not show that
        for (ident, text) in [
            ("developer", "a control: the SAME call"),
            ("developer", "Another call that shows the change is not a control"),
            ("tester", "a control: the SAME call"),
            ("reviewer", "names no control"),
        ] {
            let p = &l.graph.nodes.iter().find(|n| n.ident == ident).expect("the node").cfg.system_prompt;
            assert!(p.contains(text), "{ident}: {text}");
        }
        // the rule that files unconfirmed findings as minor must not cancel the missing proof
        let reviewer = l.graph.nodes.iter().find(|n| n.ident == "reviewer").expect("the node");
        assert!(reviewer.cfg.system_prompt.contains("The one exception is outside behaviour without proof"));
    }

    /// A developer once filtered the failing test's name away, ran the whole suite five more times, all clean, and reported
    /// success; the tester then met a failure, and the fix took a round of 11 minutes.
    #[test]
    fn the_dev_pipeline_names_a_failing_test_before_anything_else() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        for ident in ["developer", "tester"] {
            let p = &l.graph.nodes.iter().find(|n| n.ident == ident).expect("the node").cfg.system_prompt;
            assert!(p.contains("Name the failure first") && p.contains("A later clean run does not cancel a failure"), "{ident}");
        }
    }

    /// How a tool works is told by the tool's own description, which the model gets with every call, so that adding or
    /// removing a tool needs no prompt edit. A prompt names a tool only for a rule about this agent's work, and never one
    /// the agent does not have (the prompts once described tools the agents had lost, and the models used the shell
    /// for nearly everything).
    #[test]
    fn the_dev_pipeline_prompts_leave_tool_usage_to_the_tool_descriptions() {
        let l = from_json(include_str!("../workflows/dev_pipeline.relay.json")).expect("loads");
        let names: Vec<&str> = l.graph.tools.iter().map(|t| t.name.as_str()).chain(["bash", "codegraph"]).collect();
        let mut checked = 0;
        for n in l.graph.nodes.iter().filter(|n| n.kind == Kind::Agent && !n.cfg.tools.is_empty()) {
            let p = &n.cfg.system_prompt;
            checked += 1;
            let words: Vec<&str> = p.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
            for name in &names {
                // `grep` is also an ordinary verb, so it counts only when written as a call
                let named = if *name == "grep" { p.contains("grep(") } else { words.contains(name) };
                assert!(!named || n.cfg.tools.iter().any(|t| t == name), "{}: the prompt names {name}, which the agent does not have", n.name);
            }
            for t in &n.cfg.tools {
                assert!(!p.contains(&format!("{t}(")), "{}: the prompt repeats how {t} is called; its description says that", n.name);
            }
            // independent calls go in one turn: every turn re-sends the conversation
            assert!(p.contains("Batch: put independent calls in ONE turn"), "{}: the prompt does not ask for batched calls", n.name);
        }
        assert_eq!(checked, 4, "preflight, developer, tester, reviewer");
    }
}
