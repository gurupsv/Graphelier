//! Graph data model for the workflow editor (nodes, conditional rules, edges).

use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};

use crate::icons::Icon;
use crate::importer::Provenance;
use crate::theme::*;

pub type NodeId = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Start,
    Conditional,
    Merge,
    End,
    Agent,
    Tool,
    UpdateState,
    /// Pauses the run (`interrupt`) and waits for a person's reply.
    Human,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Start => "Start",
            Kind::Conditional => "Conditional",
            Kind::Merge => "Merge",
            Kind::End => "End",
            Kind::Agent => "AI agent",
            Kind::Tool => "Tool",
            Kind::UpdateState => "Update state",
            Kind::Human => "Human input",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Kind::Start => "Graph entry point",
            Kind::Conditional => "Route by state",
            Kind::Merge => "Join alternative paths",
            Kind::End => "Return final state",
            Kind::Agent => "Model with tools",
            Kind::Tool => "Call a function",
            Kind::UpdateState => "Write to graph state",
            Kind::Human => "Pause and ask a person",
        }
    }

    /// Node card size on the canvas at 100% zoom.
    pub fn size(self) -> Vec2 {
        match self {
            Kind::Start | Kind::End => vec2(150.0, 54.0),
            Kind::Conditional => vec2(220.0, 70.0),
            Kind::Merge => vec2(220.0, 66.0),
            Kind::Agent | Kind::Tool | Kind::UpdateState | Kind::Human => vec2(218.0, 74.0),
        }
    }

    pub fn inputs(self) -> usize {
        match self {
            Kind::Start => 0,
            Kind::Merge => 2,
            _ => 1,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Kind::Start => Icon::Play,
            Kind::End => Icon::Stop,
            Kind::Conditional => Icon::Conditional,
            Kind::Merge => Icon::Merge,
            Kind::Agent => Icon::Agent,
            Kind::Tool => Icon::Tool,
            Kind::UpdateState => Icon::Database,
            Kind::Human => Icon::Keyboard,
        }
    }

    /// (tile background, glyph colour)
    pub fn colors(self) -> (Color32, Color32) {
        match self {
            Kind::Start | Kind::End => (TILE_GREEN, GLYPH_GREEN),
            Kind::Conditional | Kind::Merge | Kind::Human => (TILE_AMBER, GLYPH_AMBER),
            Kind::Agent => (TILE_PURPLE, GLYPH_PURPLE),
            Kind::Tool | Kind::UpdateState => (TILE_BLUE, GLYPH_BLUE),
        }
    }

    /// Stable name used in project files.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Start => "start",
            Kind::Conditional => "conditional",
            Kind::Merge => "merge",
            Kind::End => "end",
            Kind::Agent => "agent",
            Kind::Tool => "tool",
            Kind::UpdateState => "update_state",
            Kind::Human => "human",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        [Kind::Start, Kind::Conditional, Kind::Merge, Kind::End, Kind::Agent, Kind::Tool, Kind::UpdateState, Kind::Human]
            .into_iter()
            .find(|k| k.key() == s)
    }
}

/// A routing rule on a Conditional node. `expr == None` marks the default branch.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub name: String,
    pub expr: Option<String>,
}

/// Model used for new agents. `provider:model` is what LangChain's `init_chat_model` accepts.
pub const DEFAULT_MODEL: &str = "anthropic:claude-sonnet-5-5";

/// Models offered as suggestions in the inspector (any `provider:model` string is accepted).
pub const MODEL_SUGGESTIONS: [&str; 4] = [
    "anthropic:claude-sonnet-5-5",
    "anthropic:claude-opus-5-5",
    "anthropic:claude-haiku-5-5",
    "openai:gpt-4o",
];

/// Everything a user can configure on a node. One flat struct (instead of an enum per kind) keeps
/// the fields when the kind-specific form is not shown and makes the project file simple.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCfg {
    // --- AI agent ---------------------------------------------------------------------------
    pub model: String,
    pub system_prompt: String,
    /// User message template. `{state.key}` is replaced by the value from the graph state.
    pub prompt: String,
    /// `None` leaves the provider default (some newer models reject an explicit temperature).
    pub temperature: Option<f32>,
    /// Names of tools from `Graph::tools` the agent may call.
    pub tools: Vec<String>,
    /// State key that receives the agent's final answer.
    pub output_key: String,
    /// Read `state["messages"]` as conversation history and append this turn to it.
    pub use_history: bool,
    // --- Tool (Python step) -----------------------------------------------------------------
    /// Function body. `state` is the graph state; return a dict of state updates.
    pub code: String,
    // --- Update state -----------------------------------------------------------------------
    /// `(state key, Python expression)`; `state.key` may be used inside the expression.
    pub updates: Vec<(String, String)>,
    // --- Conditional ------------------------------------------------------------------------
    /// Let a model choose the branch instead of evaluating the rules.
    pub llm_router: bool,
    pub router_model: String,
    pub router_prompt: String,
    // --- Human input ------------------------------------------------------------------------
    pub question: String,
    pub answer_key: String,
    // --- Any node ---------------------------------------------------------------------------
    /// Total attempts before the error propagates (`RetryPolicy(max_attempts=..)`); 0 = off.
    pub retry: u32,
    /// Static breakpoints (`interrupt_before` / `interrupt_after`).
    pub pause_before: bool,
    pub pause_after: bool,
    /// Free text; saved in the project file only.
    pub notes: String,
}

impl Default for NodeCfg {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.into(),
            system_prompt: String::new(),
            prompt: "{state.input}".into(),
            temperature: None,
            tools: vec![],
            output_key: String::new(),
            use_history: false,
            code: String::new(),
            updates: vec![],
            llm_router: false,
            router_model: DEFAULT_MODEL.into(),
            router_prompt: "Pick the best route for this input:\n{state.input}".into(),
            question: "Please review and reply.".into(),
            answer_key: String::new(),
            retry: 0,
            pause_before: false,
            pause_after: false,
            notes: String::new(),
        }
    }
}

impl NodeCfg {
    /// Sensible starting values for a freshly dropped node.
    pub fn for_kind(kind: Kind, ident: &str) -> Self {
        let mut c = NodeCfg::default();
        match kind {
            Kind::Agent => c.output_key = format!("{ident}_output"),
            Kind::Human => c.answer_key = format!("{ident}_answer"),
            Kind::Tool => c.code = "# `state` holds the graph state; return the keys to update.\nreturn {}".into(),
            Kind::UpdateState => c.updates = vec![("counter".into(), "state.counter + 1".into())],
            _ => {}
        }
        c
    }
}

/// A function an agent may call (`@tool`).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    pub name: String,
    /// Shown to the model: what the tool does and when to use it.
    pub description: String,
    /// Python parameter list, e.g. `city: str, units: str = "c"`.
    pub params: String,
    /// Python return annotation.
    pub returns: String,
    /// Function body.
    pub code: String,
}

/// Graph-level options.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Compile with an in-memory checkpointer (needed for human input, breakpoints and memory).
    pub checkpointer: bool,
    /// Maximum supersteps per run (LangGraph's `recursion_limit`); guards loops.
    pub recursion_limit: u32,
    /// Free-form description, written to the module docstring.
    pub description: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            checkpointer: false,
            recursion_limit: 25,
            description: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub kind: Kind,
    /// Editable display name.
    pub name: String,
    /// Code identifier: the function and LangGraph node name. Editable for nodes created in Relay.
    pub ident: String,
    /// Top-left of the card in canvas ("world") coordinates.
    pub pos: Pos2,
    pub rules: Vec<Rule>,
    pub cfg: NodeCfg,
}

/// How an edge was declared in code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    /// A normal `add_edge` / conditional branch.
    Static,
    /// One of several sources listed in `add_edge([a, b], c)`: `c` waits for all of them.
    Join,
    /// Routing decided at run time (`Command(goto=...)`, `Send`, `destinations=`). Drawn
    /// dashed and never written back by Export.
    Dynamic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: NodeId,
    pub port: usize,
    pub to: NodeId,
    pub to_port: usize,
    pub kind: EdgeKind,
}

#[derive(Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    next_id: NodeId,
    /// State schema fields `(name, type)` read from the imported source, if any.
    pub state_fields: Vec<(String, String)>,
    /// Tools agents can call (written as `@tool` functions on export).
    pub tools: Vec<ToolDef>,
    pub settings: Settings,
    /// Set when the graph was imported from Python; lets Export patch the original source.
    pub provenance: Option<Box<Provenance>>,
}

const PY_RESERVED: [&str; 40] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "state", "print", "tool", "app", "graph",
];

/// Type text for the `messages` field (LangGraph's message list reducer).
pub const MESSAGES_TYPE: &str = "Annotated[list[AnyMessage], add_messages]";

pub fn is_py_ident(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !PY_RESERVED[..35].contains(&s)
}

/// Distinct `state.<key>` references in `text` (rule expressions and `{state.key}` placeholders).
pub fn state_refs(text: &str) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("state.") {
        let boundary_ok = i == 0 || !rest[..i].chars().last().is_some_and(|c| c == '_' || c.is_alphanumeric() || c == '.');
        rest = &rest[i + 6..];
        if !boundary_ok {
            continue;
        }
        let key: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Whether `expr` does arithmetic with a number (`state.n + 1`, `state.total * 2`).
fn is_arithmetic(expr: &str) -> bool {
    let e = expr.trim();
    !e.starts_with(['"', '\'']) && e.contains(|c: char| c.is_ascii_digit()) && e.contains(['+', '-', '*', '/', '%'])
}

/// A best-guess Python type for the value of an expression (used for keys Relay adds by itself;
/// a field declared on the State & tools tab always wins).
pub fn infer_type(expr: &str) -> &'static str {
    let e = expr.trim();
    if e.starts_with(['"', '\'']) {
        "str"
    } else if e.starts_with('[') {
        "list"
    } else if e.starts_with('{') {
        "dict"
    } else if e == "True" || e == "False" {
        "bool"
    } else if e.parse::<i64>().is_ok() {
        "int"
    } else if e.parse::<f64>().is_ok() {
        "float"
    } else if is_arithmetic(e) {
        "int"
    } else {
        "str"
    }
}

/// A valid, lower-case Python identifier derived from free text ("Priority agent" -> "priority_agent").
/// Names that would shadow a keyword or a name the generated module relies on get an `_node` suffix.
pub fn slug_ident(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let mut s = s.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    if s.is_empty() {
        s = "node".into();
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s = format!("n_{s}");
    }
    if PY_RESERVED.contains(&s.as_str()) {
        s.push_str("_node");
    }
    s
}

/// Horizontal offsets (from the card centre) for `n` ports on a card `width` wide. Spacing is
/// 72 px but tightens so that many branches still fit inside the card.
pub fn port_offsets(n: usize, width: f32) -> Vec<f32> {
    let step = if n > 1 {
        72.0_f32.min((width - 28.0) / (n as f32 - 1.0))
    } else {
        0.0
    };
    (0..n)
        .map(|i| (i as f32 - (n as f32 - 1.0) / 2.0) * step)
        .collect()
}

impl Graph {
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn output_count(&self, n: &Node) -> usize {
        match n.kind {
            Kind::End => 0,
            Kind::Conditional => n.rules.len(),
            _ => 1,
        }
    }

    pub fn out_port(&self, id: NodeId, port: usize) -> Option<Pos2> {
        let n = self.node(id)?;
        let offs = port_offsets(self.output_count(n), n.kind.size().x);
        let r = Rect::from_min_size(n.pos, n.kind.size());
        Some(pos2(r.center().x + offs.get(port).copied()?, r.bottom()))
    }

    pub fn in_port(&self, id: NodeId, port: usize) -> Option<Pos2> {
        let n = self.node(id)?;
        let offs = port_offsets(n.kind.inputs(), n.kind.size().x);
        let r = Rect::from_min_size(n.pos, n.kind.size());
        Some(pos2(r.center().x + offs.get(port).copied()?, r.top()))
    }

    /// Insert a node that already has an id (project loading); later ids stay unique.
    pub fn restore_node(&mut self, node: Node) {
        self.next_id = self.next_id.max(node.id);
        self.nodes.push(node);
    }

    /// Add a node with an explicit name, identifier and rules (used by the importer).
    pub fn push_node(&mut self, kind: Kind, name: String, ident: String, rules: Vec<Rule>) -> NodeId {
        self.next_id += 1;
        let id = self.next_id;
        self.nodes.push(Node {
            id,
            kind,
            name,
            ident,
            pos: pos2(0.0, 0.0),
            rules,
            cfg: NodeCfg::default(),
        });
        id
    }

    pub fn add_node(&mut self, kind: Kind, pos: Pos2) -> NodeId {
        self.next_id += 1;
        let id = self.next_id;
        let count = self.nodes.iter().filter(|n| n.kind == kind).count() + 1;
        let (name, ident) = match kind {
            Kind::Start => ("Start".to_string(), "__start__".to_string()),
            Kind::End => ("End".to_string(), "__end__".to_string()),
            _ => {
                let name = format!("{} {}", kind.label(), count);
                let ident = self.unique_ident(&slug_ident(&name), None);
                (name, ident)
            }
        };
        let rules = if kind == Kind::Conditional {
            vec![
                Rule {
                    name: "branch_1".into(),
                    expr: Some("state.value == \"\"".into()),
                },
                Rule {
                    name: "default".into(),
                    expr: None,
                },
            ]
        } else {
            vec![]
        };
        let cfg = NodeCfg::for_kind(kind, &ident);
        self.nodes.push(Node {
            id,
            kind,
            name,
            ident,
            pos,
            rules,
            cfg,
        });
        id
    }

    /// `base` made unique among the node identifiers (ignoring node `except`).
    pub fn unique_ident(&self, base: &str, except: Option<NodeId>) -> String {
        let taken = |s: &str| self.nodes.iter().any(|n| Some(n.id) != except && n.ident == s);
        let mut name = base.to_string();
        let mut k = 2;
        while taken(&name) {
            name = format!("{base}_{k}");
            k += 1;
        }
        name
    }

    /// Whether the node's code lives in the imported Python source (so Relay must not rewrite it).
    pub fn is_imported(&self, id: NodeId) -> bool {
        self.provenance
            .as_ref()
            .is_some_and(|p| p.nodes.contains_key(&id) || p.routers.contains_key(&id))
    }

    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.retain(|n| n.id != id);
        self.edges.retain(|e| e.from != id && e.to != id);
    }

    /// Connect an output port to an input port. Each output port has at most one edge.
    pub fn connect(&mut self, from: NodeId, port: usize, to: NodeId, to_port: usize) -> bool {
        if from == to || self.out_port(from, port).is_none() || self.in_port(to, to_port).is_none()
        {
            return false;
        }
        let new = Edge {
            from,
            port,
            to,
            to_port,
            kind: EdgeKind::Static,
        };
        if self.edges.contains(&new) {
            return false;
        }
        // A conditional branch routes to exactly one place; other nodes may fan out.
        if self.node(from).is_some_and(|n| n.kind == Kind::Conditional) {
            self.edges
                .retain(|e| !(e.from == from && e.port == port && e.kind != EdgeKind::Dynamic));
        }
        self.edges.push(new);
        true
    }

    /// Insert a rule just before the default branch.
    pub fn add_rule(&mut self, id: NodeId) {
        let Some(n) = self.node_mut(id) else { return };
        if n.kind != Kind::Conditional {
            return;
        }
        let at = n.rules.len().saturating_sub(1);
        let name = format!("branch_{}", n.rules.len());
        n.rules.insert(
            at,
            Rule {
                name,
                expr: Some("state.value == \"\"".into()),
            },
        );
        for e in self.edges.iter_mut().filter(|e| e.from == id && e.port >= at) {
            e.port += 1;
        }
    }

    pub fn remove_rule(&mut self, id: NodeId, at: usize) {
        let Some(n) = self.node_mut(id) else { return };
        if at >= n.rules.len() || n.rules[at].expr.is_none() {
            return;
        }
        n.rules.remove(at);
        self.edges.retain(|e| !(e.from == id && e.port == at));
        for e in self.edges.iter_mut().filter(|e| e.from == id && e.port > at) {
            e.port -= 1;
        }
    }

    /// Human-readable problems that make the graph invalid.
    pub fn issues(&self) -> Vec<String> {
        let mut out = vec![];
        if !self.nodes.iter().any(|n| n.kind == Kind::Start) {
            out.push("No Start node".to_string());
        }
        if !self.nodes.iter().any(|n| n.kind == Kind::End) {
            out.push("No End node".to_string());
        }
        for n in &self.nodes {
            if n.kind.inputs() > 0 && !self.edges.iter().any(|e| e.to == n.id) {
                out.push(format!("{} has no incoming edge", n.name));
            }
            for p in 0..self.output_count(n) {
                if !self.edges.iter().any(|e| e.from == n.id && e.port == p) {
                    out.push(format!("{} has an unconnected output", n.name));
                    break;
                }
            }
            if self.is_imported(n.id) || matches!(n.kind, Kind::Start | Kind::End) {
                continue;
            }
            if !is_py_ident(&n.ident) {
                out.push(format!("{}: “{}” is not a valid Python name", n.name, n.ident));
            }
            if self.nodes.iter().any(|o| o.id != n.id && o.ident == n.ident) {
                out.push(format!("{}: the name “{}” is used by another node", n.name, n.ident));
            }
            match n.kind {
                Kind::Agent => {
                    if n.cfg.model.trim().is_empty() {
                        out.push(format!("{} has no model", n.name));
                    }
                    if n.cfg.output_key.trim().is_empty() {
                        out.push(format!("{} has no output key", n.name));
                    }
                    for t in &n.cfg.tools {
                        if !self.tools.iter().any(|d| &d.name == t) {
                            out.push(format!("{} uses the unknown tool “{t}”", n.name));
                        }
                    }
                }
                Kind::Human if n.cfg.answer_key.trim().is_empty() => {
                    out.push(format!("{} has no answer key", n.name));
                }
                Kind::Conditional => {
                    let mut names: Vec<&str> = vec![];
                    for r in &n.rules {
                        if names.contains(&r.name.as_str()) {
                            out.push(format!("{} has two branches named “{}”", n.name, r.name));
                        }
                        names.push(&r.name);
                        if r.name.trim().is_empty() {
                            out.push(format!("{} has an unnamed branch", n.name));
                        }
                    }
                    if n.cfg.llm_router && n.cfg.router_model.trim().is_empty() {
                        out.push(format!("{} has no router model", n.name));
                    }
                }
                _ => {}
            }
        }
        let mut tool_names: Vec<&str> = vec![];
        for t in &self.tools {
            if !is_py_ident(&t.name) {
                out.push(format!("Tool “{}” is not a valid Python name", t.name));
            }
            if tool_names.contains(&t.name.as_str()) {
                out.push(format!("Two tools are named “{}”", t.name));
            }
            tool_names.push(&t.name);
            if t.description.trim().is_empty() {
                out.push(format!("Tool “{}” needs a description (the model reads it)", t.name));
            }
        }
        // Everything should be reachable from Start, otherwise it can never run.
        if let Some(start) = self.nodes.iter().find(|n| n.kind == Kind::Start) {
            let mut seen = vec![start.id];
            let mut i = 0;
            while i < seen.len() {
                let cur = seen[i];
                for e in self.edges.iter().filter(|e| e.from == cur) {
                    if !seen.contains(&e.to) {
                        seen.push(e.to);
                    }
                }
                i += 1;
            }
            for n in &self.nodes {
                if !seen.contains(&n.id) && n.kind.inputs() > 0 && self.edges.iter().any(|e| e.to == n.id) {
                    out.push(format!("{} can't be reached from Start", n.name));
                }
            }
        }
        out
    }

    /// Every state key with its type: the declared schema, then keys that nodes read or write.
    pub fn all_state_fields(&self) -> Vec<(String, String)> {
        let mut fields = self.state_fields.clone();
        let mut add = |k: &str, t: &str| {
            let k = k.trim();
            if !k.is_empty() && !fields.iter().any(|(f, _)| f == k) {
                fields.push((k.to_string(), t.to_string()));
            }
        };
        for n in &self.nodes {
            for k in self.state_reads(n) {
                add(&k, "str");
            }
            if self.is_imported(n.id) {
                continue;
            }
            let c = &n.cfg;
            match n.kind {
                Kind::Agent => {
                    add(&c.output_key, "str");
                    for text in [&c.prompt, &c.system_prompt] {
                        for k in state_refs(text) {
                            add(&k, "str");
                        }
                    }
                    if c.use_history {
                        add("messages", MESSAGES_TYPE);
                    }
                }
                Kind::Human => {
                    add(&c.answer_key, "str");
                    for k in state_refs(&c.question) {
                        add(&k, "str");
                    }
                }
                Kind::UpdateState => {
                    for (k, e) in &c.updates {
                        // `state.n + 1` means `n` is a number; the key being set takes the value's type.
                        let numeric_ref = if is_arithmetic(e) { "int" } else { "str" };
                        for r in state_refs(e) {
                            add(&r, numeric_ref);
                        }
                        add(k, infer_type(e));
                    }
                }
                Kind::Conditional if c.llm_router => {
                    for k in state_refs(&c.router_prompt) {
                        add(&k, "str");
                    }
                }
                _ => {}
            }
        }
        fields
    }

    /// Initial state for a run: one entry per state key with an empty value of its type.
    pub fn default_input_json(&self) -> String {
        use crate::json::{string, to_string_pretty, Value};
        let kv = self
            .all_state_fields()
            .into_iter()
            .map(|(k, t)| {
                let v = if k == "input" {
                    string("Hello!")
                } else if t.contains("list") || t.contains("List") || t.contains("Sequence") {
                    Value::Arr(vec![])
                } else if t.contains("dict") || t.contains("Dict") {
                    Value::Obj(vec![])
                } else if t.starts_with("int") || t.starts_with("float") {
                    Value::Num(0.0)
                } else if t.starts_with("bool") {
                    Value::Bool(false)
                } else {
                    string("")
                };
                (k, v)
            })
            .collect();
        to_string_pretty(&Value::Obj(kv))
    }

    /// Demo graph from the Figma frame ("Support ticket triage").
    pub fn sample() -> Self {
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(368.0, 100.0));
        let route = g.add_node(Kind::Conditional, pos2(333.0, 202.0));
        let prio = g.add_node(Kind::Agent, pos2(158.0, 358.0));
        let supp = g.add_node(Kind::Agent, pos2(510.0, 358.0));
        let collect = g.add_node(Kind::Merge, pos2(333.0, 512.0));
        let end = g.add_node(Kind::End, pos2(368.0, 630.0));

        let set = |g: &mut Graph, id, name: &str, ident: &str| {
            let n = g.node_mut(id).unwrap();
            n.name = name.into();
            n.ident = ident.into();
        };
        set(&mut g, route, "Route ticket", "route_ticket");
        set(&mut g, prio, "Priority agent", "priority_agent");
        set(&mut g, supp, "Support agent", "support_agent");
        set(&mut g, collect, "Collect response", "collect_response");
        g.node_mut(route).unwrap().rules = vec![
            Rule {
                name: "urgent".into(),
                expr: Some("state.priority == \"high\"".into()),
            },
            Rule {
                name: "default".into(),
                expr: None,
            },
        ];

        g.connect(start, 0, route, 0);
        g.connect(route, 0, prio, 0);
        g.connect(route, 1, supp, 0);
        g.connect(prio, 0, collect, 0);
        g.connect(supp, 0, collect, 1);
        g.connect(collect, 0, end, 0);
        g
    }

    /// Distinct `state.<key>` references used by a node's rules.
    pub fn state_reads(&self, n: &Node) -> Vec<String> {
        let mut keys: Vec<String> = vec![];
        for r in &n.rules {
            if let Some(expr) = r.expr.as_ref().filter(|_| !n.cfg.llm_router) {
                for k in state_refs(expr) {
                    if !keys.contains(&k) {
                        keys.push(k);
                    }
                }
            }
        }
        keys
    }
}

impl ToolDef {
    /// Names of the ready-made tools offered by "Add tool".
    pub const PRESETS: [&'static str; 4] = ["Blank tool", "Calculator", "Current time", "Fetch a URL"];

    pub fn preset(which: &str) -> ToolDef {
        let t = |name: &str, description: &str, params: &str, code: &str| ToolDef {
            name: name.into(),
            description: description.into(),
            params: params.into(),
            returns: "str".into(),
            code: code.into(),
        };
        match which {
            "Calculator" => t(
                "calculator",
                "Evaluate an arithmetic expression such as '2 * (3 + 4)'.",
                "expression: str",
                "import ast\nimport operator as op\n\nops = {ast.Add: op.add, ast.Sub: op.sub, ast.Mult: op.mul, ast.Div: op.truediv, ast.Pow: op.pow, ast.USub: op.neg}\n\n\ndef ev(node):\n    if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):\n        return node.value\n    if isinstance(node, ast.BinOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.left), ev(node.right))\n    if isinstance(node, ast.UnaryOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.operand))\n    raise ValueError(\"unsupported expression\")\n\n\nreturn str(ev(ast.parse(expression, mode=\"eval\").body))",
            ),
            "Current time" => t(
                "current_time",
                "Get the current date and time in UTC (ISO 8601).",
                "",
                "from datetime import datetime, timezone\n\nreturn datetime.now(timezone.utc).isoformat()",
            ),
            "Fetch a URL" => t(
                "fetch_url",
                "Download a web page or API response and return the first 4000 characters.",
                "url: str",
                "import urllib.request\n\nwith urllib.request.urlopen(url, timeout=10) as response:\n    return response.read(4000).decode(\"utf-8\", \"replace\")",
            ),
            _ => t("my_tool", "Describe what this tool does and when the model should use it.", "query: str", "return query"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connecting_replaces_edge_on_same_output_port() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
        let before = g.edges.len();
        assert!(g.connect(route, 0, end, 0));
        assert_eq!(g.edges.len(), before); // replaced, not added
        assert!(!g.connect(route, 0, route, 0)); // no self loops
    }

    #[test]
    fn add_rule_inserts_before_default_and_shifts_edges() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        g.add_rule(route);
        let n = g.node(route).unwrap();
        assert_eq!(n.rules.len(), 3);
        assert!(n.rules[2].expr.is_none(), "default stays last");
        // the old default edge (port 1) must now be on port 2
        assert!(g.edges.iter().any(|e| e.from == route && e.port == 2));
        assert!(!g.edges.iter().any(|e| e.from == route && e.port == 1));
        // the new branch has no edge yet -> graph is invalid
        assert!(!g.issues().is_empty());
        g.remove_rule(route, 1);
        assert_eq!(g.node(route).unwrap().rules.len(), 2);
        assert!(g.edges.iter().any(|e| e.from == route && e.port == 1));
        assert!(g.issues().is_empty());
    }

    #[test]
    fn default_rule_cannot_be_removed() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        g.remove_rule(route, 1);
        assert_eq!(g.node(route).unwrap().rules.len(), 2);
    }

    #[test]
    fn removing_a_node_removes_its_edges_and_flags_issues() {
        let mut g = Graph::sample();
        let prio = g.nodes.iter().find(|n| n.ident == "priority_agent").unwrap().id;
        g.remove_node(prio);
        assert_eq!(g.edges.len(), 4);
        assert!(!g.issues().is_empty());
    }

    #[test]
    fn update_state_infers_numeric_and_literal_types() {
        let mut g = Graph::default();
        let u = g.add_node(Kind::UpdateState, pos2(0.0, 0.0));
        g.node_mut(u).unwrap().cfg.updates = vec![
            ("counter".into(), "state.counter + 1".into()),
            ("label".into(), "\"done\"".into()),
            ("items".into(), "[]".into()),
            ("ok".into(), "True".into()),
            ("n".into(), "3".into()),
        ];
        let f: std::collections::HashMap<_, _> = g.all_state_fields().into_iter().collect();
        assert_eq!(f["counter"], "int");
        assert_eq!(f["label"], "str");
        assert_eq!((f["items"].as_str(), f["ok"].as_str(), f["n"].as_str()), ("list", "bool", "int"));
        assert!(g.default_input_json().contains("\"counter\": 0"));
    }

    #[test]
    fn state_reads_are_deduplicated() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        g.node_mut(route).unwrap().rules[0].expr =
            Some("state.priority == \"high\" and state.priority != state.tier".into());
        let reads = g.state_reads(g.node(route).unwrap());
        assert_eq!(reads, vec!["priority".to_string(), "tier".to_string()]);
    }

    #[test]
    fn port_offsets_are_centred() {
        assert_eq!(port_offsets(1, 220.0), vec![0.0]);
        assert_eq!(port_offsets(2, 220.0), vec![-36.0, 36.0]);
        assert_eq!(port_offsets(3, 220.0), vec![-72.0, 0.0, 72.0]);
        // many branches tighten so they stay inside the card
        let o = port_offsets(8, 220.0);
        assert!(o.iter().all(|x| x.abs() <= 110.0 - 14.0 + 0.01));
    }
}
