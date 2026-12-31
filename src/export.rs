//! Export the graph as a LangGraph (Python) module.
//!
//! * A graph built in the editor is generated from scratch.
//! * A graph that was *imported* is exported by patching the original source: only the builder
//!   wiring (`add_node` / `add_edge` / ...) is regenerated, everything else (imports, the state
//!   schema, node function bodies, helpers) is kept byte for byte. The result is always written
//!   next to the original as `<name>.graphelier.py`; the imported file itself is never touched.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::importer::Provenance;
use crate::model::{EdgeKind, Graph, Kind, Node, NodeId};
use crate::nodegen::{self, py_str};
#[cfg(test)]
use crate::nodegen::py_expr;

pub struct Plan {
    pub path: PathBuf,
    pub code: String,
    /// What the user should know about how the file was produced.
    pub note: String,
}

pub fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let s = s.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    if s.is_empty() {
        "workflow".into()
    } else {
        s
    }
}

/// Which of `START` / `END` may be written as names (otherwise the string keys are used).
type Consts = (bool, bool);

fn node_ref(g: &Graph, id: NodeId, consts: Consts) -> String {
    match g.node(id).map(|n| n.kind) {
        Some(Kind::Start) => if consts.0 { "START".into() } else { py_str("__start__") },
        Some(Kind::End) => if consts.1 { "END".into() } else { py_str("__end__") },
        _ => py_str(g.node(id).map_or("", |n| n.ident.as_str())),
    }
}

/// A float for Python: `0.5`, `2.0`.
fn py_float(x: f64) -> String {
    if x.fract() == 0.0 { format!("{x:.1}") } else { format!("{x}") }
}

/// `retry_policy=..`, `cache_policy=..`, `defer=True`, `error_handler=..` of a node written by Graphelier (`NodeCfg`
/// reliability settings); `graphelier_run.py` `build_app` passes the same options.
fn reliability_args(g: &Graph, n: &Node) -> String {
    let c = &n.cfg;
    let mut out = String::new();
    if c.retry > 0 {
        let mut p = vec![format!("max_attempts={}", c.retry)];
        if c.retry_initial > 0.0 {
            p.push(format!("initial_interval={}", py_float(c.retry_initial)));
        }
        if c.retry_backoff > 0.0 {
            p.push(format!("backoff_factor={}", py_float(c.retry_backoff)));
        }
        if c.retry_max_interval > 0.0 {
            p.push(format!("max_interval={}", py_float(c.retry_max_interval)));
        }
        if c.retry_no_jitter {
            p.push("jitter=False".into());
        }
        let on: Vec<String> = c.retry_on.iter().map(|e| e.trim()).filter(|e| !e.is_empty()).map(py_str).collect();
        if !on.is_empty() {
            p.push(format!("retry_on=_exceptions([{}])", on.join(", ")));
        }
        out.push_str(&format!(", retry_policy=RetryPolicy({})", p.join(", ")));
    }
    if c.cache {
        out.push_str(&if c.cache_ttl > 0 { format!(", cache_policy=CachePolicy(key_func=_cache_key(), ttl={})", c.cache_ttl) } else { ", cache_policy=CachePolicy(key_func=_cache_key())".into() });
    }
    if c.defer {
        out.push_str(", defer=True");
    }
    let target = c.on_error.trim();
    if !target.is_empty() {
        let to = match g.nodes.iter().find(|t| t.ident == target) {
            Some(t) if t.kind == Kind::End => py_str("__end__"),
            _ => py_str(target),
        };
        out.push_str(&format!(", error_handler=_on_error({}, {to})", py_str(&crate::model::error_key_of(c))));
    }
    out
}

/// `add_node` arguments for a node written by Graphelier: `"ident", ident[, retry_policy=..][, destinations=..]`.
fn add_node_args(g: &Graph, n: &Node, func: &str) -> String {
    let retry = reliability_args(g, n);
    // async code and a timeout run through `_bounded` (the graph stays synchronous)
    let asy = n.kind == Kind::Tool && n.cfg.code_async;
    let func = match (asy, n.cfg.timeout > 0.0 && n.kind != Kind::Human) {
        (_, true) => format!("_bounded({func}, {})", py_float(n.cfg.timeout)),
        (true, false) => format!("_bounded({func})"),
        _ => func.to_string(),
    };
    // where a node may send the run besides its edges (agent handoffs): LangGraph draws them, Graphelier's importer reads them
    let handoffs: Vec<String> = n.cfg.handoffs.iter().map(|h| h.trim()).filter(|h| !h.is_empty()).map(py_str).collect();
    let destinations = match handoffs.as_slice() {
        _ if n.kind != Kind::Agent => String::new(),
        [] => String::new(),
        [one] => format!(", destinations=({one},)"),
        many => format!(", destinations=({})", many.join(", ")),
    };
    format!("{}, {func}{retry}{destinations}", py_str(&n.ident))
}

/// The builder statements for the current graph (without indentation).
fn wiring_lines(
    g: &Graph,
    builder: &str,
    consts: Consts,
    router_name: &dyn Fn(&Node) -> String,
    node_args: &dyn Fn(&Node) -> String,
    with_map: &dyn Fn(&Node) -> bool,
) -> Vec<String> {
    let mut lines = vec![];
    for n in &g.nodes {
        // an agent that is only asked is a tool, not a node of the graph
        if !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional) && !g.is_helper(n) {
            lines.push(format!("{builder}.add_node({})", node_args(n)));
        }
    }
    let mut joined: HashSet<NodeId> = HashSet::new();
    for e in &g.edges {
        if e.kind == EdgeKind::Dynamic {
            continue;
        }
        let (Some(from), Some(to)) = (g.node(e.from), g.node(e.to)) else { continue };
        if from.kind == Kind::Conditional {
            continue; // written with the conditional's incoming edge
        }
        if from.commands() || from.code_routes() {
            continue; // the node's Command(goto=..) routes it; `Command[Literal[..]]` tells LangGraph where it may go
        }
        if to.kind == Kind::Conditional {
            let keys = branch_keys(g, to);
            // a "for each item" router returns Sends itself (its path_map only draws the edges): never the lambda
            let fan_out = !to.maps() && !to.sends_tasks() && keys.iter().any(|(_, k)| k.len() > 1);
            let mapping: Vec<String> =
                keys.iter().flat_map(|(_, k)| k.iter().map(|(key, t)| format!("{}: {}", py_str(key), node_ref(g, *t, consts)))).collect();
            // a branch with several destinations: the router still returns its branch name, a lambda turns it into the
            // list of path_map keys and LangGraph runs those nodes in parallel (`fan_out_lambda`, read back by the importer)
            let path = if fan_out { fan_out_lambda(&keys, &router_name(to), to.picks_many()) } else { router_name(to) };
            let map = if fan_out || to.maps() || to.picks_many() || with_map(to) { format!(", {{{}}}", mapping.join(", ")) } else { String::new() };
            lines.push(format!("{builder}.add_conditional_edges({}, {path}{map})", node_ref(g, from.id, consts)));
        } else if e.kind == EdgeKind::Join {
            if !joined.insert(e.to) {
                continue;
            }
            let srcs: Vec<String> = g
                .edges
                .iter()
                .filter(|x| x.to == e.to && x.kind == EdgeKind::Join)
                .map(|x| node_ref(g, x.from, consts))
                .collect();
            lines.push(format!("{builder}.add_edge([{}], {})", srcs.join(", "), node_ref(g, e.to, consts)));
        } else {
            lines.push(format!(
                "{builder}.add_edge({}, {})",
                node_ref(g, from.id, consts),
                node_ref(g, to.id, consts)
            ));
        }
    }
    lines
}

/// The path_map keys of a router, per branch: `(branch, [(key, destination)])`. A branch with one destination keeps its
/// name as the key (the form Graphelier always wrote); one with several gets `branch:destination` keys, since a path_map key
/// names one node. A branch with no destination has none. `tools/graphelier_run.py` `branch_keys` is the same rule.
pub fn branch_keys(g: &Graph, router: &Node) -> Vec<(String, Vec<(String, NodeId)>)> {
    router
        .rules
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let targets = g.targets(router.id, i);
            let keys = if targets.len() == 1 {
                vec![(r.name.clone(), targets[0])]
            } else {
                targets
                    .iter()
                    .map(|&t| {
                        let dest = g.node(t).map_or(String::new(), |n| if n.kind == Kind::End { "__end__".into() } else { n.ident.clone() });
                        (format!("{}:{dest}", r.name), t)
                    })
                    .collect()
            };
            (r.name.clone(), keys)
        })
        .collect()
}

/// `lambda state: {"a": ["a:x", "a:y"], "b": ["b"]}[router(state)]`: the path of a router with a branch that fans out.
fn fan_out_lambda(keys: &[(String, Vec<(String, NodeId)>)], router: &str, several: bool) -> String {
    let lists: Vec<String> = keys
        .iter()
        .map(|(branch, k)| format!("{}: [{}]", py_str(branch), k.iter().map(|(key, _)| py_str(key)).collect::<Vec<_>>().join(", ")))
        .collect();
    if several {
        // the router returns a list of branches: their destinations are joined
        format!("lambda state: sum(map({{{}}}.get, {router}(state)), [])", lists.join(", "))
    } else {
        format!("lambda state: {{{}}}[{router}(state)]", lists.join(", "))
    }
}

/// Does the compiled graph need a checkpointer (human input, breakpoints, or asked for)?
pub fn needs_checkpointer(g: &Graph) -> bool {
    g.settings.checkpointer || g.nodes.iter().any(|n| n.kind == Kind::Human || n.cfg.pause_before || n.cfg.pause_after || (matches!(n.kind, Kind::Agent | Kind::ToolNode) && !n.cfg.approve_tools.is_empty()))
}

/// Does a node written by Graphelier cache its results (`NodeCfg::cache`)? Then the graph compiles with `cache=_node_cache()`.
pub fn uses_cache(g: &Graph) -> bool {
    g.nodes.iter().any(|n| n.cfg.cache && !g.is_imported(n.id) && !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional))
}

fn name_list(g: &Graph, pred: impl Fn(&Node) -> bool) -> String {
    let v: Vec<String> = g
        .nodes
        .iter()
        .filter(|n| pred(n) && !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional))
        .map(|n| py_str(&n.ident))
        .collect();
    format!("[{}]", v.join(", "))
}

/// Generate a complete module from scratch.
const LANGFUSE_HELPER: &str = r#"

def _langfuse_callbacks() -> list:
    """The Langfuse handler when LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY are set (GRAPHLR_LANGFUSE=0 turns it off)."""
    if (os.environ.get("GRAPHLR_LANGFUSE") or os.environ.get("RELAY_LANGFUSE")) == "0":
        return []
    if not (os.environ.get("LANGFUSE_PUBLIC_KEY") and os.environ.get("LANGFUSE_SECRET_KEY")):
        return []
    try:
        from langfuse.langchain import CallbackHandler
    except ImportError:
        import sys

        print("Langfuse keys are set but the langfuse package is missing: pip install langfuse", file=sys.stderr)
        return []
    try:
        return [CallbackHandler()]
    except Exception as e:  # noqa: BLE001 - tracing must never break a run
        import sys

        print(f"Langfuse tracing is off: {type(e).__name__}: {e}", file=sys.stderr)
        return []
"#;

pub fn langgraph_python(g: &Graph, workflow: &str) -> String {
    // State schema: declared fields first, then every key that a node reads or writes.
    let fields = g.all_state_fields();
    let mut state = String::from("class State(TypedDict, total=False):\n");
    if fields.is_empty() {
        state.push_str("    pass\n");
    }
    let tolerant = g.needs_tolerant_history();
    for (k, t) in &fields {
        // `issues` reports such a type; the module must not run whatever it says when it is imported
        let t = if tolerant && k == "messages" {
            crate::model::TOLERANT_MESSAGES_TYPE
        } else if crate::model::type_allowed(t) {
            t.as_str()
        } else {
            "object"
        };
        state.push_str(&format!("    {k}: {t}\n"));
    }

    let mut defs = String::new();
    let resolved: Vec<Node> = g.nodes.iter().filter(|n| !matches!(n.kind, Kind::Start | Kind::End)).map(|n| g.resolved(n)).collect();
    let code_nodes: Vec<&Node> = resolved.iter().collect();
    // Package mode: tools from the library are imported, not written out (see toolpkg.rs).
    let mut packaged: Vec<String> = vec![];
    for t in nodegen::tools_for(g, &code_nodes) {
        if crate::toolpkg::from_package(g, &t) {
            packaged.push(t.name.clone());
        } else {
            defs.push_str(&format!("{}\n\n", nodegen::tool_def(&t)));
        }
    }
    for n in &code_nodes {
        match n.kind {
            Kind::Conditional => defs.push_str(&format!("{}\n\n", nodegen::router_def_in(g, &n.ident, "State", n))),
            _ => defs.push_str(&format!("{}\n\n", nodegen::node_def_in(g, n, "State"))),
        }
    }

    let mut wiring = String::from("graph = StateGraph(State)\n");
    for l in wiring_lines(g, "graph", (true, true), &|n| n.ident.clone(), &|n| add_node_args(g, n, &n.ident), &|_| true) {
        wiring.push_str(&l);
        wiring.push('\n');
    }
    // CHECKPOINT_URL picks a durable store (SQLite, Postgres); unset keeps an in-memory one when the graph needs it.
    let mut opts: Vec<String> = vec![format!("checkpointer=_checkpointer({})", if needs_checkpointer(g) { "True" } else { "False" })];
    let before = name_list(g, |n| n.cfg.pause_before);
    if before != "[]" {
        opts.push(format!("interrupt_before={before}"));
    }
    let after = name_list(g, |n| n.cfg.pause_after);
    if after != "[]" {
        opts.push(format!("interrupt_after={after}"));
    }
    if uses_cache(g) {
        opts.push("cache=_node_cache()".into());
    }
    wiring.push_str(&format!("\napp = graph.compile({})\n", opts.join(", ")));

    let initial = crate::json::to_string(&crate::json::parse(&g.default_input_json()).unwrap_or(crate::json::Value::Obj(vec![])));
    // Tracing is opt-in: only a workflow whose Environment declares the Langfuse key gets the code (the same rule
    // `runtime::requirements` uses to add the package). It runs as a script; an importer passes its own callbacks.
    let traced = g.env.iter().any(|v| v.name.trim() == "LANGFUSE_PUBLIC_KEY");
    let (helper, attach, flush) = if traced {
        (LANGFUSE_HELPER, "    config[\"callbacks\"] = _langfuse_callbacks()\n", "    for handler in config[\"callbacks\"]:\n        from langfuse import get_client\n\n        get_client().flush()  # a short-lived process must send what is still queued\n")
    } else {
        ("", "", "")
    };
    let tail = format!(
        "{helper}\n\nif __name__ == \"__main__\":\n    import json\n    import sys\n\n    initial = json.loads(sys.argv[1] if len(sys.argv) > 1 else {})\n    # a thread id as the second argument continues that thread (with a durable CHECKPOINT_URL); else a new one\n    thread = sys.argv[2] if len(sys.argv) > 2 else __import__(\"uuid\").uuid4().hex\n    print(f\"thread id: {{thread}}\", file=sys.stderr)\n    config = {{\"recursion_limit\": {}, \"max_concurrency\": {}, \"configurable\": {{\"thread_id\": thread}}}}\n{attach}    print(json.dumps(app.invoke(initial, config), indent=2, default=str))\n{flush}",
        py_str(&initial),
        g.settings.recursion_limit.max(1),
        // the workflow's setting, then the variable, then nothing (LangGraph sets no limit)
        match g.settings.max_concurrency {
            0 => "_max_concurrency()".to_string(),
            n => n.to_string(),
        }
    );

    let body = format!("{state}\n\n{defs}{wiring}{tail}");
    let helpers = nodegen::helpers_for(&body, "");
    let all = format!("{body}{helpers}");
    let mut imports = nodegen::imports_for(&all, "");
    imports.insert((false, "from typing import TypedDict".into()));
    imports.insert((true, "from langgraph.graph import END, START, StateGraph".into()));
    if !packaged.is_empty() {
        imports.insert((true, format!("from {} import {}", crate::toolpkg::MODULE, packaged.join(", "))));
    }
    // `from typing import Annotated` and `TypedDict` share one line.
    let mut lines: Vec<String> = imports.into_iter().map(|(_, l)| l).collect();
    if lines.iter().any(|l| l == "from typing import Annotated") {
        lines.retain(|l| l != "from typing import Annotated");
        for l in lines.iter_mut().filter(|l| *l == "from typing import TypedDict") {
            *l = "from typing import Annotated, TypedDict".into();
        }
    }
    // stdlib first, then third-party (isort style)
    let group = |l: &str| {
        if l.starts_with("import ") || l.starts_with("from functools") || l.starts_with("from typing") {
            0
        } else {
            1
        }
    };
    lines.sort_by_key(|l| (group(l), l.starts_with("from"), l.clone()));
    let mut desc = if g.settings.description.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n{}", nodegen::doc_lines(g.settings.description.trim()))
    };
    // Which environment variables the module reads (names only, never values).
    let mut names: Vec<String> = g.env.iter().filter(|v| crate::env::valid_name(v.name.trim())).map(|v| v.name.trim().to_string()).collect();
    for spec in [&g.settings.default_model].into_iter().chain(g.nodes.iter().flat_map(|n| [&n.cfg.model, &n.cfg.router_model])) {
        if let Some((var, _)) = crate::env::model_var(spec) {
            if body.contains(&format!("\"{var}\"")) && !names.iter().any(|n| n == var) {
                names.push(var.to_string());
            }
        }
    }
    if !names.is_empty() {
        desc.push_str(&format!("\n\nEnvironment variables: {}.", names.join(", ")));
    }
    if !packaged.is_empty() {
        let need = crate::toolpkg::needed_version(g).unwrap_or_default();
        desc.push_str(&format!("\n\nTools imported from the {} package ({}): {}. Install it with: pip install \"{}>={need}\".", crate::toolpkg::DIST, crate::toolpkg::MODULE, packaged.join(", "), crate::toolpkg::DIST));
    }
    format!(
        "\"\"\"{} — generated by Graphelier.{desc}\"\"\"\n\n{}\n\n\n{helpers}{body}",
        nodegen::doc_escape(workflow),
        lines.join("\n"),
    )
}

fn fresh_name(src: &str, taken: &HashSet<String>, base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while src.contains(&format!("def {name}(")) || taken.contains(&name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

/// Everything the exporter has to add to or take from an imported source.
struct Prepared {
    /// New or replaced function definitions (routers, stubs for new nodes).
    new_defs: String,
    /// Spans of router definitions that are replaced.
    delete: Vec<Range<usize>>,
    router_name: HashMap<NodeId, String>,
    new_node_names: HashMap<NodeId, String>,
}

fn prepare(g: &Graph, p: &Provenance, allow_delete: bool) -> Prepared {
    let state = p.state_name.as_str();
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = Prepared {
        new_defs: String::new(),
        delete: vec![],
        router_name: HashMap::new(),
        new_node_names: HashMap::new(),
    };

    // Original router defs that an untouched router still uses must stay.
    let mut keep_def: HashSet<(usize, usize)> = HashSet::new();
    for n in g.nodes.iter().filter(|n| n.kind == Kind::Conditional) {
        if let Some(rs) = p.routers.get(&n.id) {
            if n.rules == rs.rules {
                if let Some(sp) = &rs.def_span {
                    keep_def.insert((sp.start, sp.end));
                }
            }
        }
    }

    for n in g.nodes.iter().filter(|n| n.kind == Kind::Conditional) {
        match p.routers.get(&n.id) {
            Some(rs) if n.rules == rs.rules => {
                out.router_name.insert(n.id, rs.callable.clone());
            }
            Some(rs) => {
                let fn_name = rs.callable.rsplit('.').next().unwrap_or(&rs.callable).to_string();
                // Rules that still call the original function must not replace it.
                let wraps = n
                    .rules
                    .iter()
                    .any(|r| r.expr.as_deref().is_some_and(|e| e.contains(&format!("{fn_name}(state)"))));
                let replaceable = rs
                    .def_span
                    .as_ref()
                    .filter(|sp| allow_delete && !rs.callable.contains('.') && !wraps && !keep_def.contains(&(sp.start, sp.end)));
                let name = if let Some(sp) = replaceable {
                    out.delete.push(sp.clone());
                    rs.callable.clone()
                } else {
                    fresh_name(&p.source, &taken, &format!("{}_graphelier", n.ident))
                };
                let n = g.resolved(n);
                let def = if rs.attributes && !n.cfg.llm_router && !n.maps() { nodegen::attribute_router_def(&name, state, &n) } else { nodegen::router_def_in(g, &name, state, &n) };
                out.new_defs.push_str(&format!("{def}\n\n"));
                taken.insert(name.clone());
                out.router_name.insert(n.id, name);
            }
            None => {
                let name = fresh_name(&p.source, &taken, &n.ident);
                out.new_defs.push_str(&format!("{}\n\n", nodegen::router_def_in(g, &name, state, &g.resolved(n))));
                taken.insert(name.clone());
                out.router_name.insert(n.id, name);
            }
        }
    }
    let mut fresh: Vec<Node> = vec![];
    for n in g.nodes.iter().filter(|n| !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional)) {
        if !p.nodes.contains_key(&n.id) {
            let mut stub = g.resolved(n);
            stub.ident = fresh_name(&p.source, &taken, &n.ident);
            taken.insert(stub.ident.clone());
            out.new_node_names.insert(n.id, stub.ident.clone());
            fresh.push(stub);
        }
    }
    // Tools that new agents call (unless the source already defines them) come before the nodes.
    let refs: Vec<&Node> = fresh.iter().collect();
    let mut tools = String::new();
    for t in nodegen::tools_for(g, &refs) {
        if !p.source.contains(&format!("def {}(", t.name)) {
            tools.push_str(&format!("{}\n\n", nodegen::tool_def(&t)));
        }
    }
    out.new_defs = format!("{tools}{}", out.new_defs);
    for stub in &fresh {
        out.new_defs.push_str(&format!("{}\n\n", nodegen::node_def_in(g, stub, state)));
    }
    out
}

fn node_args(g: &Graph, p: &Provenance, prep: &Prepared, n: &Node) -> String {
    match p.nodes.get(&n.id) {
        Some(src) => src.args.clone(),
        None => {
            let f = prep.new_node_names.get(&n.id).cloned().unwrap_or_else(|| n.ident.clone());
            add_node_args(g, n, &f)
        }
    }
}

/// Patch the imported source with the current graph. Everything except the builder statements
/// (and routers/stubs for new or edited nodes) is preserved exactly.
pub fn patch(g: &Graph, p: &Provenance) -> Result<String, String> {
    if let Some(b) = &p.blocker {
        return Err(b.clone());
    }
    if crate::importer::breakpoints_of(g) != p.breakpoints {
        return Err("breakpoints changed, and the source's compile() call isn't rewritten".into());
    }
    let prep = prepare(g, p, true);
    let lines = wiring_lines(
        g,
        &p.builder,
        (p.uses_start, p.uses_end),
        &|n| prep.router_name.get(&n.id).cloned().unwrap_or_else(|| n.ident.clone()),
        &|n| node_args(g, p, &prep, n),
        &|n| p.routers.get(&n.id).is_none_or(|rs| rs.had_map || rs.rules != n.rules),
    );
    let mut wiring_text = String::new();
    for l in &lines {
        wiring_text.push_str(&p.indent);
        wiring_text.push_str(l);
        wiring_text.push('\n');
    }

    let mut edits: Vec<(usize, usize, String)> = vec![];
    // a cached node of Graphelier's needs a cache on the source's own compile()
    let mut compile_args = String::new();
    if uses_cache(g) {
        let calls = compile_calls(&p.source, &p.builder);
        if calls.is_empty() {
            return Err("a node caches its results, and the source has no compile() call to give a cache".into());
        }
        for (at, comma, has_cache) in calls {
            if !has_cache {
                compile_args = format!("{}cache=_node_cache()", if comma { ", " } else { "" });
                edits.push((at, at, compile_args.clone()));
            }
        }
    }
    let last = p.wiring.len().saturating_sub(1);
    for (i, sp) in p.wiring.iter().enumerate() {
        edits.push((sp.start, sp.end, if i == last { wiring_text.clone() } else { String::new() }));
    }
    let mut seen = HashSet::new();
    for d in &prep.delete {
        if seen.insert((d.start, d.end)) {
            edits.push((d.start, d.end, String::new()));
        }
    }
    if !prep.new_defs.is_empty() || wiring_text.contains("RetryPolicy(") || wiring_text.contains("key_func=_cache_key(") || !compile_args.is_empty() {
        let support = nodegen::support_for(&format!("{}{wiring_text}{compile_args}", prep.new_defs), &p.source);
        edits.push((p.defs_at, p.defs_at, format!("{support}{}", prep.new_defs)));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    for w in edits.windows(2) {
        if w[0].1 > w[1].0 {
            return Err("edited regions overlap".into());
        }
    }
    let mut out = p.source.clone();
    for (a, b, text) in edits.into_iter().rev() {
        if b > out.len() || a > b {
            return Err("source positions are out of range".into());
        }
        out.replace_range(a..b, &text);
    }
    Ok(out)
}

/// The `<builder>.compile(..)` calls of `source`: where its closing parenthesis is, whether an argument there needs a
/// comma before it, and whether it already passes `cache=`.
fn compile_calls(source: &str, builder: &str) -> Vec<(usize, bool, bool)> {
    use crate::pysrc::Tok;
    let receiver = builder.rsplit('.').next().unwrap_or(builder);
    let is_op = |t: &Tok, op: &str| matches!(t, Tok::Op(o) if *o == op);
    let toks = crate::pysrc::lex(source);
    let mut out = vec![];
    for i in 2..toks.len().saturating_sub(1) {
        let call = matches!(&toks[i].tok, Tok::Name(n) if n == "compile")
            && is_op(&toks[i - 1].tok, ".")
            && matches!(&toks[i - 2].tok, Tok::Name(n) if n == receiver)
            && is_op(&toks[i + 1].tok, "(");
        if !call {
            continue;
        }
        let (mut depth, mut has_cache) = (0, false);
        for j in i + 1..toks.len() {
            let t = &toks[j].tok;
            if ["(", "[", "{"].iter().any(|o| is_op(t, o)) {
                depth += 1;
            } else if [")", "]", "}"].iter().any(|o| is_op(t, o)) {
                depth -= 1;
                if depth == 0 {
                    let before = toks[..j].iter().rev().find(|t| !matches!(t.tok, Tok::Newline)).map(|t| &t.tok);
                    let comma = before.is_some_and(|b| !is_op(b, "(") && !is_op(b, ","));
                    out.push((toks[j].span.start, comma, has_cache));
                    break;
                }
            } else if depth == 1 && matches!(t, Tok::Name(n) if n == "cache") && toks.get(j + 1).is_some_and(|n| is_op(&n.tok, "=")) {
                has_cache = true;
            }
        }
    }
    out
}

/// For sources whose builder code can't be edited in place: keep the file as it is and append the
/// current graph as `graphelier_graph` / `graphelier_app`, reusing the functions already defined above.
pub fn append(g: &Graph, p: &Provenance) -> Option<String> {
    if !p.module_level || p.builder.contains('.') {
        return None;
    }
    let prep = prepare(g, p, false);
    let mut out = p.source.clone();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n\n# " );
    out.push_str(&"-".repeat(75));
    out.push_str("\n# Graph regenerated by Graphelier. The builder code above is unchanged;\n# `graphelier_app` is the current version of the graph.\n# ");
    out.push_str(&"-".repeat(75));
    out.push_str("\nfrom langgraph.graph import StateGraph as _GraphelierStateGraph\n");
    let appended_wiring: String = wiring_lines(
        g,
        "graphelier_graph",
        (false, false),
        &|n| prep.router_name.get(&n.id).cloned().unwrap_or_else(|| n.ident.clone()),
        &|n| node_args(g, p, &prep, n),
        &|n| p.routers.get(&n.id).is_none_or(|rs| rs.had_map || rs.rules != n.rules),
    )
    .join("\n");
    let cache = if uses_cache(g) { "cache=_node_cache()" } else { "" };
    out.push_str(&nodegen::support_for(&format!("{}{appended_wiring}{cache}", prep.new_defs), &p.source));
    out.push_str("\n\n");
    out.push_str(&prep.new_defs);
    out.push_str(&format!("graphelier_graph = _GraphelierStateGraph({})\n", p.state_name));
    let lines = wiring_lines(
        g,
        "graphelier_graph",
        (false, false),
        &|n| prep.router_name.get(&n.id).cloned().unwrap_or_else(|| n.ident.clone()),
        &|n| node_args(g, p, &prep, n),
        &|n| p.routers.get(&n.id).is_none_or(|rs| rs.had_map || rs.rules != n.rules),
    );
    for l in lines {
        out.push_str(&l);
        out.push('\n');
    }
    // breakpoints need a checkpointer; the source's own compile() keeps whatever else it was given
    let mut opts = vec![];
    for (key, list) in [("interrupt_before", name_list(g, |n| n.cfg.pause_before)), ("interrupt_after", name_list(g, |n| n.cfg.pause_after))] {
        if list != "[]" {
            opts.push(format!("{key}={list}"));
        }
    }
    if !opts.is_empty() {
        out.push_str("from langgraph.checkpoint.memory import InMemorySaver as _GraphelierInMemorySaver\n");
        opts.insert(0, "checkpointer=_GraphelierInMemorySaver()".into());
    }
    if uses_cache(g) {
        opts.push("cache=_node_cache()".to_string());
    }
    out.push_str(&format!("graphelier_app = graphelier_graph.compile({})\n", opts.join(", ")));
    Some(out)
}

/// The code made of an imported graph, and how.
enum How {
    /// The source's own builder statements were rewritten.
    Patched,
    /// The builder could not be edited, so the graph follows the source as `graphelier_app`.
    Appended(String),
    /// Written from the graph alone.
    Regenerated(String),
}

fn imported_code(g: &Graph, p: &Provenance, workflow: &str) -> (String, How) {
    match patch(g, p) {
        Ok(code) => (code, How::Patched),
        Err(why) => match append(g, p) {
            Some(code) => (code, How::Appended(why)),
            None => (langgraph_python(g, workflow), How::Regenerated(why)),
        },
    }
}

/// Whether `code`, made of `g`, is what would be made of `source` imported afresh: nothing that reaches the code was
/// edited, so the source itself says the same thing, better.
fn unedited(code: &str, workflow: &str, source: &str, path: Option<&Path>) -> bool {
    crate::importer::import_python(source, path).is_ok_and(|fresh| match fresh.graph.provenance.as_deref() {
        Some(p) => imported_code(&fresh.graph, p, workflow).0 == code,
        None => langgraph_python(&fresh.graph, workflow) == code,
    })
}

const COPY_NOTE: &str = "an exact copy of the file you imported, which is unchanged";

/// Where the export of an imported file goes: `<stem>.graphelier.py` beside it, never over it.
fn beside(source: Option<&Path>, workflow: &str, cwd: &Path) -> PathBuf {
    let dir = source
        .and_then(Path::parent)
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cwd.to_path_buf());
    let stem = source
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .map(|s| s.trim_end_matches(".relay").trim_end_matches(".graphelier").to_string())
        .unwrap_or_else(|| slug(workflow));
    let path = dir.join(format!("{stem}.graphelier.py"));
    // an export written under the old name keeps it: a build may run that file, and two exports would drift apart
    let old = dir.join(format!("{stem}.relay.py"));
    let path = if old.is_file() && !path.exists() && source != Some(old.as_path()) { old } else { path };
    if source == Some(path.as_path()) {
        dir.join(format!("{stem}.graphelier.new.py"))
    } else {
        path
    }
}

/// Decide where to write and what to write. This is what a run of an imported workflow executes, so it has to hold a
/// graph the runner can find; [`export_plan`] is what Export writes.
pub fn plan(g: &Graph, workflow: &str, cwd: &Path) -> Plan {
    let Some(p) = g.provenance.as_deref() else {
        return Plan {
            path: cwd.join(format!("{}.py", slug(workflow))),
            code: langgraph_python(g, workflow),
            note: String::new(),
        };
    };
    let path = beside(p.path.as_deref(), workflow, cwd);
    let (code, how) = imported_code(g, p, workflow);
    let (code, note) = match how {
        How::Patched if unedited(&code, workflow, &p.source, p.path.as_deref()) => (p.source.clone(), COPY_NOTE.to_string()),
        How::Patched => (code, "your original file is unchanged".to_string()),
        How::Appended(why) => (code, format!("couldn't edit the builder in place ({why}), so the graph is appended as `graphelier_app`; your original file is unchanged")),
        How::Regenerated(why) => (code, format!("regenerated from scratch ({why}), so your function bodies were not carried over")),
    };
    Plan { path, code, note }
}

/// What Export writes: [`plan`], except that an imported workflow nobody edited is always an exact copy of its file,
/// also where a run has to add to it or write it anew. A converted custom workflow class keeps no file: converting is
/// the point there.
pub fn export_plan(g: &Graph, workflow: &str, cwd: &Path) -> Plan {
    let mut plan = plan(g, workflow, cwd);
    let (source, path) = match (&g.provenance, &g.original) {
        (Some(p), _) => (&p.source, p.path.as_deref()),
        (None, Some(o)) => {
            plan.path = beside(o.path.as_deref(), workflow, cwd);
            (&o.source, o.path.as_deref())
        }
        (None, None) => return plan,
    };
    if plan.code != *source && unedited(&plan.code, workflow, source, path) {
        plan.code = source.clone();
        plan.note = COPY_NOTE.to_string();
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text people type ends up in docstrings: whatever it is, the module stays valid Python that says the same.
    #[test]
    fn quotes_and_backslashes_in_names_and_descriptions_stay_valid_python() {
        let texts = ["say \"hi\"", "C:\\new\\users", "ends in \\", "\"\"\"", "four \"\"\"\"", "\\\"", "two\nlines \"\"\"x\"\"", "\\N{x} \\u12"];
        let script = r#"
import ast, json, sys
for text, code in json.load(sys.stdin):
    module = ast.parse(code)
    assert text in ast.get_docstring(module, clean=False), text
    docs = [ast.get_docstring(f, clean=False) or "" for f in module.body if isinstance(f, ast.FunctionDef)]
    assert sum(text.replace("\n", " ") in d for d in docs) >= 3, (text, docs)
"#;
        let mut cases = vec![];
        for text in texts {
            let mut g = Graph::sample();
            g.settings.description = text.into();
            for n in g.nodes.iter_mut().filter(|n| !matches!(n.kind, Kind::Start | Kind::End)) {
                n.name = text.into();
            }
            for t in g.tools.iter_mut() {
                t.description = text.into();
            }
            let code = langgraph_python(&g, text);
            cases.push(crate::json::Value::Arr(vec![crate::json::string(text), crate::json::string(&code)]));
        }
        use std::process::{Command, Stdio};
        let Ok(mut py) = Command::new("python3").arg("-c").arg(script).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return };
        let input = crate::json::to_string(&crate::json::Value::Arr(cases));
        std::io::Write::write_all(&mut py.stdin.take().unwrap(), input.as_bytes()).unwrap();
        let out = py.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn rewrites_state_access() {
        assert_eq!(py_expr("state.priority == \"high\""), "state[\"priority\"] == \"high\"");
        // not a `state` identifier
        assert_eq!(py_expr("mystate.x == 1"), "mystate.x == 1");
        assert_eq!(py_expr("state.get(\"n\", 0) > state.get"), "state.get(\"n\", 0) > state[\"get\"]");
        assert_eq!(py_expr("len(state.items) > 2"), "len(state[\"items\"]) > 2");
    }

    #[test]
    fn exports_sample_graph() {
        let g = Graph::sample();
        let py = langgraph_python(&g, "Support ticket triage");
        assert!(py.contains("add_conditional_edges(START, route_ticket, {"), "{py}");
        assert!(py.contains("\"urgent\": \"priority_agent\""));
        assert!(py.contains("graph.add_edge(\"collect_response\", END)"));
        assert!(py.contains("def route_ticket(state: State) -> str:"));
    }

    #[test]
    fn sample_graph_is_valid() {
        assert!(Graph::sample().issues().is_empty());
    }

    #[test]
    fn slug_works() {
        assert_eq!(slug("Support ticket triage"), "support_ticket_triage");
        assert_eq!(slug("!!!"), "workflow");
    }

    #[test]
    fn last_rule_is_the_fallback() {
        let g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap();
        let def = nodegen::router_def("route_ticket", "State", route);
        assert!(def.contains("if state[\"priority\"] == \"high\":\n        return \"urgent\""));
        assert!(def.trim_end().ends_with("return \"default\""));
    }
}

#[cfg(test)]
mod authoring_tests {
    use super::*;
    use crate::importer::import_python;
    use crate::model::{Graph, Kind};
    use egui::pos2;

    fn demo() -> Graph {
        crate::project::from_json(include_str!("../fixtures/authoring_demo.relay.json")).unwrap().graph
    }

    /// Build a small workflow the way a user would: drop blocks, name them, connect them.
    #[test]
    fn a_workflow_built_from_scratch_exports_valid_wiring() {
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let agent = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let gate = g.add_node(Kind::Conditional, pos2(0.0, 200.0));
        let human = g.add_node(Kind::Human, pos2(0.0, 300.0));
        let end = g.add_node(Kind::End, pos2(0.0, 400.0));
        g.node_mut(agent).unwrap().name = "Draft writer".into();
        g.node_mut(agent).unwrap().ident = "draft_writer".into();
        g.node_mut(gate).unwrap().rules[0].expr = Some("len(state.draft_writer_output) > 20".into());
        assert!(g.issues().iter().any(|i| i.contains("unconnected")));
        g.connect(start, 0, agent, 0);
        g.connect(agent, 0, gate, 0);
        g.connect(gate, 0, human, 0);
        g.connect(gate, 1, end, 0);
        g.connect(human, 0, end, 0);
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let py = langgraph_python(&g, "Draft review");
        assert!(py.contains("graph.add_edge(START, \"draft_writer\")"), "{py}");
        assert!(py.contains("graph.add_conditional_edges(\"draft_writer\", conditional_1, {\"branch_1\": \"human_input_1\", \"default\": END})"), "{py}");
        assert!(py.contains("app = graph.compile(checkpointer=_checkpointer(True))"), "a human node needs one: {py}");
        assert!(py.contains("def _checkpointer(needed: bool):") && py.contains("CHECKPOINT_URL"), "{py}");
        assert!(py.contains("thread = sys.argv[2] if len(sys.argv) > 2 else"), "{py}");
        assert!(py.contains("draft_writer_output: str"), "{py}");
        // a graph that needs none still lets CHECKPOINT_URL add a durable store
        let plain = langgraph_python(&crate::docs::blank_graph(), "Plain");
        assert!(plain.contains("app = graph.compile(checkpointer=_checkpointer(False))"), "{plain}");
    }

    #[test]
    fn a_tool_is_written_only_when_an_agent_uses_it() {
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let py = langgraph_python(&g, "Bash tool");
        assert!(py.contains("@tool\ndef bash(command: str, timeout: int = 60) -> str:"), "{py}");
        assert!(py.contains("tools=[bash]"), "{py}");
        assert!(py.contains("import os\n") && py.contains("from langchain_core.tools import tool"), "{py}");
        assert!(py.contains("cwd=root") && py.contains("GRAPHLR_PROJECT_DIR"), "{py}");
        for n in g.nodes.iter_mut() {
            n.cfg.tools.clear();
        }
        let py = langgraph_python(&g, "Bash tool");
        assert!(!py.contains("def bash("), "unused tools stay out of the module: {py}");
    }

    #[test]
    fn invalid_authoring_is_reported() {
        let mut g = demo();
        let agent = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        g.node_mut(agent).unwrap().cfg.model.clear();
        assert!(!g.issues().iter().any(|i| i.contains("has no model")), "an empty model inherits the workflow default");
        g.settings.default_model.clear();
        g.node_mut(agent).unwrap().cfg.tools = vec!["nope".into()];
        g.node_mut(agent).unwrap().ident = "bad name".into();
        let issues = g.issues().join("\n");
        assert!(issues.contains("has no model"), "{issues}");
        assert!(issues.contains("unknown tool"), "{issues}");
        assert!(issues.contains("not a valid Python name"), "{issues}");
    }

    #[test]
    fn exported_authoring_demo_imports_back_with_kinds_and_edges() {
        let g = demo();
        let py = langgraph_python(&g, "Answer review");
        let imp = import_python(&py, None).unwrap();
        let kinds = |g: &Graph, k: Kind| g.nodes.iter().filter(|n| n.kind == k).count();
        for k in [Kind::Agent, Kind::Human, Kind::UpdateState, Kind::Tool, Kind::Conditional] {
            assert_eq!(kinds(&imp.graph, k), kinds(&g, k), "{k:?}\n{py}");
        }
        // every destination of the original graph is still reachable after re-import
        assert_eq!(imp.graph.edges.len(), g.edges.len(), "{:?}", imp.warnings);
    }

    #[test]
    fn agents_without_a_model_use_the_workflow_default_read_from_the_environment() {
        let mut g = demo();
        let agent = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        g.node_mut(agent).unwrap().cfg.model.clear();
        g.env = vec![crate::env::EnvVar::new("OPENAI_API_KEY", "sk-super-secret", true), crate::env::EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false)];
        let py = langgraph_python(&g, "x");
        assert!(py.contains("init_chat_model(os.environ.get(\"LLM_MODEL\", \"anthropic:claude-sonnet-5-5\"), **_llm_options())"), "{py}");
        assert!(py.contains("import os\n"), "{py}");
        assert!(py.contains("Environment variables: OPENAI_API_KEY, OPENAI_BASE_URL, LLM_MODEL."), "{py}");
        // values never reach the generated code
        assert!(!py.contains("sk-super-secret") && !py.contains("localhost:8000"), "{py}");
    }

    #[test]
    fn retry_and_breakpoints_are_exported() {
        let mut g = demo();
        let note = g.nodes.iter().find(|n| n.ident == "note").unwrap().id;
        g.node_mut(note).unwrap().cfg.pause_before = true;
        g.node_mut(note).unwrap().cfg.retry = 4;
        let py = langgraph_python(&g, "x");
        assert!(py.contains("graph.add_node(\"note\", note, retry_policy=RetryPolicy(max_attempts=4))"), "{py}");
        assert!(py.contains("interrupt_before=[\"note\"]"), "{py}");
    }

    #[test]
    fn join_edges_export_as_one_add_edge_list() {
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let a = g.add_node(Kind::Tool, pos2(0.0, 0.0));
        let b = g.add_node(Kind::Tool, pos2(0.0, 0.0));
        let m = g.add_node(Kind::Merge, pos2(0.0, 0.0));
        let e = g.add_node(Kind::End, pos2(0.0, 0.0));
        g.connect(s, 0, a, 0);
        g.connect(s, 0, b, 0);
        g.connect(a, 0, m, 0);
        g.connect(b, 0, m, 1);
        g.connect(m, 0, e, 0);
        for ed in g.edges.iter_mut().filter(|x| x.to == m) {
            ed.kind = EdgeKind::Join;
        }
        let py = langgraph_python(&g, "x");
        assert!(py.contains("graph.add_edge([\"tool_1\", \"tool_2\"], \"merge_1\")"), "{py}");
    }

    #[test]
    fn new_agent_added_to_an_imported_graph_brings_its_imports_and_tools() {
        let src = include_str!("../fixtures/command_routing.py");
        let imp = import_python(src, None).unwrap();
        let mut g = imp.graph;
        let id = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        g.node_mut(id).unwrap().cfg.tools = vec!["calc".into()];
        g.tools.push(crate::model::ToolDef::preset("Current time"));
        g.tools[0].name = "calc".into();
        let p = g.provenance.as_deref().unwrap();
        let code = patch(&g, p).expect("command_routing.py can be patched in place");
        {
            assert!(code.contains("def calc("), "{code}");
            assert!(code.contains("from langchain.agents import create_agent"), "{code}");
            let ident = g.node(id).unwrap().ident.clone();
            assert!(code.contains(&format!("def {ident}(")), "{code}");
            assert!(code.find("def calc(").unwrap() < code.find("builder = StateGraph").unwrap(), "{code}");
        }
    }
}
