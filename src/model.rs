//! Graph data model for the workflow editor (nodes, conditional rules, edges).

use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};

use crate::env::{self, EnvVar};
use crate::icons::Icon;
use crate::importer::Provenance;
use crate::theme::*;

pub type NodeId = u32;

/// Where a problem of the workflow is, so a list of problems can take the user there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Node(NodeId),
    /// Something the graph as a whole is missing.
    Graph,
    /// A setting of the workflow, on the State & tools tab.
    Workflow(Part),
}

/// The parts of a workflow's settings that can have a problem.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    State,
    Tools,
    McpServers,
    Variables,
    SharedInstructions,
}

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
    /// Runs another Graphelier project folder as one step (`NodeCfg::subgraph`).
    Subgraph,
    /// One model call over `state.messages`: with `ToolNode` and a Conditional it is an agent loop drawn out.
    Model,
    /// Runs the tools the latest model reply asked for (LangGraph's `ToolNode`).
    ToolNode,
}

impl Kind {
    /// Has a list of tools (`NodeCfg::tools`).
    pub fn takes_tools(self) -> bool {
        matches!(self, Kind::Agent | Kind::Model | Kind::ToolNode)
    }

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
            Kind::Subgraph => "Subgraph",
            Kind::Model => "Model",
            Kind::ToolNode => "Tool node",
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
            Kind::Subgraph => "Run another workflow",
            Kind::Model => "One model call",
            Kind::ToolNode => "Run requested tools",
        }
    }

    /// `corner` (top left) moved so that the centre of the card is on the grid. The centre, because that is where the
    /// lines leave, whatever the size of the card and the direction of flow.
    pub fn on_grid(self, corner: Pos2) -> Pos2 {
        let half = self.size() / 2.0;
        let c = corner + half;
        pos2(snapped(c.x, GRID), snapped(c.y, GRID)) - half
    }

    /// Node card size on the canvas at 100% zoom (even numbers, so a card on the grid has a whole-numbered corner).
    pub fn size(self) -> Vec2 {
        match self {
            Kind::Start | Kind::End => vec2(150.0, 54.0),
            Kind::Conditional => vec2(220.0, 70.0),
            Kind::Merge => vec2(220.0, 66.0),
            Kind::Agent | Kind::Tool | Kind::UpdateState | Kind::Human | Kind::Subgraph | Kind::Model | Kind::ToolNode => vec2(218.0, 74.0),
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
            Kind::Agent | Kind::Model => Icon::Agent,
            Kind::Tool | Kind::ToolNode => Icon::Tool,
            Kind::UpdateState => Icon::Database,
            Kind::Human => Icon::Keyboard,
            Kind::Subgraph => Icon::FrameworkGraph,
        }
    }

    /// (tile background, glyph colour)
    pub fn colors(self) -> (Color32, Color32) {
        match self {
            Kind::Start | Kind::End => (pal().tile_green, pal().glyph_green),
            Kind::Conditional | Kind::Merge | Kind::Human => (pal().tile_amber, pal().glyph_amber),
            Kind::Agent | Kind::Model => (pal().primary_soft, pal().primary),
            Kind::Tool | Kind::UpdateState | Kind::ToolNode => (pal().tile_blue, pal().glyph_blue),
            Kind::Subgraph => (pal().primary_soft, pal().primary),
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
            Kind::Subgraph => "subgraph",
            Kind::Model => "model",
            Kind::ToolNode => "tool_node",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        [Kind::Start, Kind::Conditional, Kind::Merge, Kind::End, Kind::Agent, Kind::Tool, Kind::UpdateState, Kind::Human, Kind::Subgraph, Kind::Model, Kind::ToolNode]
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
/// Workflow default model: read from `LLM_MODEL` when set, else Claude Sonnet. Agents with no model of
/// their own use it, so one environment variable switches the provider for every agent.
pub const DEFAULT_MODEL_SPEC: &str = "$LLM_MODEL|anthropic:claude-sonnet-5-5";

/// Models offered as suggestions in the inspector (any `provider:model` string is accepted).
pub const MODEL_SUGGESTIONS: [&str; 4] = [
    "anthropic:claude-sonnet-5-5",
    "anthropic:claude-opus-5-5",
    "anthropic:claude-haiku-5-5",
    "openai:gpt-4o",
];

/// Everything a user can configure on a node. One flat struct (instead of an enum per kind) keeps
/// State key that holds an agent's own conversation when `NodeCfg::resume` is on.
pub fn conversation_key(ident: &str) -> String {
    format!("{ident}_conversation")
}

/// the fields when the kind-specific form is not shown and makes the project file simple.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCfg {
    // --- AI agent ---------------------------------------------------------------------------
    /// `provider:model`, `$VAR` / `$VAR|fallback` (read from an environment variable), or empty to
    /// use the workflow's default model.
    pub model: String,
    pub system_prompt: String,
    /// Agent and Model nodes: end the system prompt with the workflow's shared instructions
    /// (`Settings::shared_prompt_file` / `shared_prompt`). Saved only when off.
    pub shared_prompt: bool,
    /// User message template. `{state.key}` is replaced by the value from the graph state.
    pub prompt: String,
    /// `None` leaves the provider default (some newer models reject an explicit temperature).
    pub temperature: Option<f32>,
    /// Reasoning effort of this node's model calls (agent and LLM router), one of `REASONING_LEVELS`
    /// (`reasoning_effort=` of `init_chat_model`). Empty uses `LLM_REASONING_EFFORT` from the environment,
    /// and the provider's default when that is unset too.
    pub reasoning: String,
    /// Names of tools from `Graph::tools` the agent may call.
    pub tools: Vec<String>,
    /// State key that receives the agent's final answer.
    pub output_key: String,
    /// Read `state["messages"]` as conversation history and append this turn to it.
    pub use_history: bool,
    /// On a later visit (a loop sends the run back), continue the agent's own earlier conversation (its prompts,
    /// tool calls and results, kept in `<ident>_conversation`) instead of starting from scratch: nothing is re-read
    /// and the provider's prompt cache matches the whole earlier part.
    pub resume: bool,
    /// Once the conversation passes `clear_after` tokens, tool results older than the latest `keep_tool_results`
    /// are replaced by a short placeholder before each model call (LangChain's `ClearToolUsesEdit`). 0 = off.
    pub keep_tool_results: u32,
    /// State keys whose values are appended to the user message as labelled sections (empty ones are left out),
    /// e.g. the preflight's report for the developer. Keys the message already mentions as `{state.key}` are skipped.
    pub context_keys: Vec<String>,
    /// Token count (approximate) from which old tool results are cleared. 0 = `LLM_CLEAR_AFTER`, else LangChain's default.
    pub clear_after: u32,
    /// Structured output: `(name, type, description)` per field (`ANSWER_TYPES`). Set = the agent answers with these
    /// fields (`response_format`), and its output key holds them as a dict instead of text.
    pub answer_fields: Vec<(String, String, String)>,
    /// Token count (approximate) from which older messages are replaced by a summary. 0 = `LLM_SUMMARIZE_AFTER`, unset = off.
    pub summarize_after: u32,
    /// Latest messages kept word for word when summarising. 0 = `LLM_SUMMARIZE_KEEP`, else LangChain's default.
    pub summarize_keep: u32,
    /// Messages the shared `messages` history holds after this agent; older ones are removed. 0 =
    /// `LLM_HISTORY_MESSAGES`, else all of them. Only with `use_history`.
    pub keep_history: u32,
    /// The same limit counted in tokens (approximately; the latest message always stays). 0 = `LLM_HISTORY_TOKENS`,
    /// else no token limit.
    pub keep_history_tokens: u32,
    /// Models tried in turn when a model call fails (`provider:model`, `$VAR`, `$VAR|fallback`). Empty = `LLM_FALLBACK_MODELS`.
    pub fallback_models: Vec<String>,
    /// Personal data the agent's model must not see or say (`PII_TYPES`); empty = `LLM_PII_TYPES`.
    pub pii_types: Vec<String>,
    /// `PII_STRATEGIES`; empty = `LLM_PII_STRATEGY`, else LangChain's own (redact).
    pub pii_strategy: String,
    /// A regex that stops the run when a message matches it; empty = `LLM_BLOCK_PATTERN`.
    pub block_pattern: String,
    /// Tools of this agent whose calls wait for a person's approval (approve / edit / reject) before they run.
    pub approve_tools: Vec<String>,
    /// Model calls one agent run may make; 0 = `LLM_MAX_MODEL_CALLS`, unset there too = no limit (the agent ends at it).
    pub max_model_calls: u32,
    /// Tool calls one agent run may make; 0 = `LLM_MAX_TOOL_CALLS`, unset = no limit (later calls are refused).
    pub max_tool_calls: u32,
    /// Request timeout of this node's model calls in seconds; 0 = `LLM_TIMEOUT`, unset = the provider's.
    pub llm_timeout: f32,
    /// Retries of a failed model call; `None` = `LLM_MAX_RETRIES` (0 is a value: no retries).
    pub llm_max_retries: Option<u32>,
    /// Longest answer in tokens; 0 = `LLM_MAX_TOKENS`, unset = the provider's.
    pub max_tokens: u32,
    /// Nucleus sampling, 0 to 1; `None` = `LLM_TOP_P`.
    pub top_p: Option<f32>,
    /// Sampling seed; `None` = `LLM_SEED`.
    pub seed: Option<u64>,
    /// Which tool the model uses: "", auto, required, none or a tool name; empty = `LLM_TOOL_CHOICE`.
    pub tool_choice: String,
    /// May one reply call several tools; `None` = `LLM_PARALLEL_TOOL_CALLS`.
    pub parallel_tool_calls: Option<bool>,
    /// Further arguments of the provider's chat model as a JSON object; empty = `LLM_MODEL_ARGS`. Never secrets.
    pub model_args: String,
    // --- Tool (Python step) -----------------------------------------------------------------
    /// Function body. `state` is the graph state; return a dict of state updates.
    pub code: String,
    // --- Update state -----------------------------------------------------------------------
    /// `(state key, Python expression)`; `state.key` may be used inside the expression.
    pub updates: Vec<(String, String)>,
    // --- Conditional ------------------------------------------------------------------------
    /// Let a model choose the branch instead of evaluating the rules.
    pub llm_router: bool,
    /// Same forms as `model`; empty uses the workflow default.
    pub router_model: String,
    pub router_prompt: String,
    /// What the router's model is told after the routes; `{routes}` = the route names. Empty = "Answer with exactly one
    /// of: {routes}".
    pub router_instruction: String,
    /// The model answers through a tool whose `route` must be one of the names (`with_structured_output`) instead of text.
    pub router_structured: bool,
    /// An LLM router that may take several branches at once; they run in parallel.
    pub router_multi: bool,
    /// State key of the task an LLM router gives each branch it uses (LangGraph `Send`); empty = no tasks.
    pub router_send: String,
    /// A map router's worker input, a Python expression over `state.<key>` and `item`; empty = the state plus the item.
    pub map_payload: String,
    /// A Tool node whose code returns `Command(goto=..)`: its edges are the places it may go, not edges of their own.
    pub goto_code: bool,
    /// Map mode (rule routers): the state key holding a list. Non-empty = the first branch's nodes run once per item, in
    /// parallel (LangGraph `Send`), the second (default) branch is taken when the list is empty.
    pub map_over: String,
    /// The key each run of a map branch finds its item under (the rest of the state comes along).
    pub map_as: String,
    // --- Agent handoffs ---------------------------------------------------------------------
    /// Idents of nodes this agent may hand the run over to: one `transfer_to_<ident>(task)` tool each, which ends the
    /// agent and continues at that node (`Command(goto=.., graph=Command.PARENT)`), the task in the agent's output key.
    pub handoffs: Vec<String>,
    // --- Sub-agents (agent as a tool) -------------------------------------------------------
    /// Idents of agents this agent may ask: one `ask_<ident>(task)` tool each. The asked agent starts with an empty
    /// conversation, returns only its answer and writes nothing to state.
    pub subagents: Vec<String>,
    /// On the asked agent: when to ask it (the tool's description).
    pub ask_description: String,
    // --- Human input ------------------------------------------------------------------------
    pub question: String,
    pub answer_key: String,
    // --- Subgraph ---------------------------------------------------------------------------
    /// The project folder it runs: relative to this workflow's folder, or absolute.
    pub subgraph: String,
    /// `(subgraph key, this workflow's key)` passed in; none = every key both workflows have.
    pub subgraph_inputs: Vec<(String, String)>,
    /// `(this workflow's key, subgraph key)` taken back; none = every key both workflows have.
    pub subgraph_outputs: Vec<(String, String)>,
    // --- Any node ---------------------------------------------------------------------------
    /// Total attempts before the error propagates (`RetryPolicy(max_attempts=..)`); 0 = off.
    pub retry: u32,
    /// The rest of the retry policy, used only when `retry` is set; 0 = LangGraph's default
    /// (`initial_interval` 0.5 s, `backoff_factor` 2, `max_interval` 128 s).
    pub retry_initial: f64,
    pub retry_backoff: f64,
    pub retry_max_interval: f64,
    /// Waits exactly the computed interval (`jitter=False`); off = LangGraph's random jitter.
    pub retry_no_jitter: bool,
    /// Exception classes that are retried, by name (`ValueError`, `httpx.HTTPError`); none = LangGraph's default.
    pub retry_on: Vec<String>,
    /// Reuse the node's result for the same input (`CachePolicy`); the graph then compiles with an in-memory cache.
    pub cache: bool,
    /// Seconds a cached result stays valid; 0 = for the whole process.
    pub cache_ttl: u32,
    /// Run the node only when the run is about to end (`defer=True`): it waits for every other branch.
    pub defer: bool,
    /// Tool nodes: the code is a coroutine (`async def`, may `await`); it still runs in a synchronous graph (`_bounded`).
    pub code_async: bool,
    /// Seconds a call of the node may take before it fails with TimeoutError; 0 = no limit. Not for human input.
    pub timeout: f64,
    /// When the node fails (after its retries): go on at this node (ident; End allowed) instead of failing the run.
    pub on_error: String,
    /// The state key that gets "<node>: <ErrorType>: <message>"; empty = `error`.
    pub error_key: String,
    /// Static breakpoints (`interrupt_before` / `interrupt_after`).
    pub pause_before: bool,
    pub pause_after: bool,
    /// Free text; saved in the project file only.
    pub notes: String,
}

/// Field types of a structured answer (`NodeCfg::answer_fields`; `_answer_format` maps them to JSON schema). Besides
/// these a type may be `enum:one|two`, and any type may end in `?` (the model may leave the field out).
pub const ANSWER_TYPES: [&str; 7] = ["str", "int", "float", "bool", "list[str]", "object", "list[object]"];

/// What is wrong with a node's tool choice and provider arguments, without the node's name (`graphelier_run.py`
/// `option_problems`: same texts).
fn option_problems(c: &NodeCfg) -> Vec<String> {
    let mut out = vec![];
    let choice = c.tool_choice.trim();
    if !matches!(choice, "" | "auto" | "required" | "none") && !c.tools.iter().any(|t| t == choice) {
        out.push(format!("tool choice “{choice}” is not auto, required, none or a tool it uses"));
    }
    let args = c.model_args.trim();
    if !args.is_empty() {
        match crate::json::parse(args) {
            Ok(v @ crate::json::Value::Obj(_)) => {
                if let Some(k) = secret_key(&v) {
                    out.push(format!("provider arguments cannot hold “{k}”: secrets come from the environment"));
                }
            }
            _ => out.push("provider arguments are not a JSON object".into()),
        }
    }
    out
}

/// The first key, at any depth, that would put a credential into a project file.
fn secret_key(v: &crate::json::Value) -> Option<String> {
    use crate::json::Value;
    match v {
        Value::Obj(pairs) => pairs.iter().find_map(|(k, v)| {
            let low = k.to_lowercase();
            let secret = ["api_key", "apikey", "secret", "password", "authorization", "header", "credential"].iter().any(|w| low.contains(w)) || low == "token" || low.ends_with("_token");
            if secret {
                Some(k.clone())
            } else {
                secret_key(v)
            }
        }),
        Value::Arr(items) => items.iter().find_map(secret_key),
        _ => None,
    }
}

/// What is wrong with a node's answer fields, without the node's name (`graphelier_run.py` `answer_problems`: same texts).
fn answer_field_problems(fields: &[(String, String, String)]) -> Vec<String> {
    let mut out = vec![];
    let base = |t: &str| t.trim().trim_end_matches('?').to_string();
    let is_object = |t: &str| matches!(base(t).as_str(), "object" | "list[object]");
    for (i, (f, t, _)) in fields.iter().enumerate() {
        let (f, t) = (f.trim(), t.trim());
        if !f.split('.').all(is_py_ident) {
            out.push(format!("answer field “{f}” is not a valid Python name"));
        } else if fields[..i].iter().any(|(g, _, _)| g.trim() == f) {
            out.push(format!("two answer fields are named “{f}”"));
        } else if let Some((parent, _)) = f.rsplit_once('.') {
            if !fields[..i].iter().any(|(g, u, _)| g.trim() == parent && is_object(u)) {
                out.push(format!("answer field “{f}” needs an object or list[object] field “{parent}” listed before it"));
            }
        }
        let kind = base(t);
        if let Some(choices) = kind.strip_prefix("enum:") {
            let all: Vec<&str> = choices.split('|').map(str::trim).collect();
            if all.iter().any(|c| c.is_empty()) || all.iter().enumerate().any(|(j, c)| all[..j].contains(c)) {
                out.push(format!("answer field “{f}” needs different, non-empty choices separated by |"));
            }
        } else if !ANSWER_TYPES.contains(&kind.as_str()) || t.ends_with("??") {
            out.push(format!("answer field “{f}” has the type “{t}”; use one of {}, enum:a|b", ANSWER_TYPES.join(", ")));
        }
        let prefix = format!("{f}.");
        if is_object(t) && !fields.iter().any(|(g, _, _)| g.trim().starts_with(&prefix)) {
            out.push(format!("answer field “{f}” is an object with no fields: add one named “{f}.name”"));
        }
    }
    out
}

/// Values of `NodeCfg::reasoning` and `LLM_REASONING_EFFORT` (passed to the provider as `reasoning_effort`;
/// OpenAI knows none .. xhigh, Anthropic low .. max: a provider rejects a level it does not know).
pub const REASONING_LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

impl Default for NodeCfg {
    fn default() -> Self {
        Self {
            model: String::new(),
            system_prompt: String::new(),
            shared_prompt: true,
            prompt: "{state.input}".into(),
            temperature: None,
            reasoning: String::new(),
            tools: vec![],
            output_key: String::new(),
            use_history: false,
            resume: false,
            keep_tool_results: 0,
            context_keys: vec![],
            clear_after: 0,
            answer_fields: vec![],
            summarize_after: 0,
            summarize_keep: 0,
            keep_history: 0,
            keep_history_tokens: 0,
            fallback_models: vec![],
            pii_types: vec![],
            pii_strategy: String::new(),
            block_pattern: String::new(),
            approve_tools: vec![],
            max_model_calls: 0,
            max_tool_calls: 0,
            llm_timeout: 0.0,
            llm_max_retries: None,
            max_tokens: 0,
            top_p: None,
            seed: None,
            tool_choice: String::new(),
            parallel_tool_calls: None,
            model_args: String::new(),
            code: String::new(),
            updates: vec![],
            llm_router: false,
            router_model: String::new(),
            router_prompt: "Pick the best route for this input:\n{state.input}".into(),
            router_instruction: String::new(),
            router_structured: false,
            router_multi: false,
            router_send: String::new(),
            map_payload: String::new(),
            goto_code: false,
            map_over: String::new(),
            map_as: "item".into(),
            handoffs: vec![],
            subagents: vec![],
            ask_description: String::new(),
            question: "Please review and reply.".into(),
            answer_key: String::new(),
            subgraph: String::new(),
            subgraph_inputs: vec![],
            subgraph_outputs: vec![],
            retry: 0,
            retry_initial: 0.0,
            retry_backoff: 0.0,
            retry_max_interval: 0.0,
            retry_no_jitter: false,
            retry_on: vec![],
            cache: false,
            cache_ttl: 0,
            defer: false,
            code_async: false,
            timeout: 0.0,
            on_error: String::new(),
            error_key: String::new(),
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
            Kind::Model => {
                c.output_key = format!("{ident}_output");
                c.prompt = "{state.input}".into();
            }
            Kind::Human => c.answer_key = format!("{ident}_answer"),
            Kind::Tool => c.code = "# `state` holds the graph state; return the keys to update.\nreturn {}".into(),
            Kind::UpdateState => c.updates = vec![("counter".into(), "state.counter + 1".into())],
            _ => {}
        }
        c
    }
}

/// A function an agent may call (`@tool`).
#[derive(Clone, Debug, PartialEq, Default)]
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
    /// The library tool this is a copy of (`toollib.rs`); `None` for a tool written here.
    pub origin: Option<ToolOrigin>,
    /// What the model is told about each parameter: `(parameter name, description)`; written as
    /// `name: Annotated[type, "description"]`, so the model's tool schema carries it.
    pub arg_docs: Vec<(String, String)>,
    /// The body gets `state`: a copy of the workflow state as it was when the agent was called (read only).
    pub reads_state: bool,
    /// An exception in the body is returned to the model as `error: Type: message` instead of failing the run.
    pub errors_to_model: bool,
    /// The body is a coroutine (`async def`: it may `await`); it still runs in synchronous agents (`_sync_also`).
    pub is_async: bool,
    /// State keys the body may set with `_write_state(key, value)`, comma separated; the node that ran the tool
    /// returns them with its own update.
    pub writes: String,
    /// The body returns `(content, artifact)`: the model reads `content`, `artifact` stays on the tool message.
    pub artifact: bool,
    /// Python written before the function: the classes (e.g. pydantic models) its parameters are typed with.
    pub models: String,
}

impl ToolDef {
    /// The names in `writes`, without blanks or repeats.
    pub fn write_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for k in self.writes.split(',').map(str::trim) {
            if !k.is_empty() && !out.iter().any(|x| x == k) {
                out.push(k.to_string());
            }
        }
        out
    }

    /// The parameter list with each described parameter as `Annotated[type, "description"]` (`Any` when it has no
    /// type); `None` when there is nothing to describe or the list is not a plain one (`toolparams::parse`).
    pub fn described_params(&self) -> Option<String> {
        let docs: Vec<&(String, String)> = self.arg_docs.iter().filter(|(n, d)| !n.trim().is_empty() && !d.trim().is_empty()).collect();
        if docs.is_empty() {
            return None;
        }
        let mut rows = crate::toolparams::parse(&self.params)?;
        for r in &mut rows {
            if let Some((_, d)) = docs.iter().find(|(n, _)| n.trim() == r.name.trim()) {
                let ty = if r.ty.trim().is_empty() { "Any" } else { r.ty.trim() };
                r.ty = format!("Annotated[{ty}, {}]", crate::nodegen::py_str(d.trim()));
            }
        }
        Some(crate::toolparams::join(&rows))
    }

    /// A note for a tool that still has the code of an earlier, unsafe preset. It is shown when the workflow is opened
    /// and does not stop a run; a copy that was edited is the user's own code and gets none.
    pub fn outdated_warning(&self) -> Option<String> {
        let code = self.code.trim();
        let (preset, risk, fix) = if OLD_FETCH_URL_CODE.contains(&code) {
            ("Fetch a URL", "it can read local files or cloud metadata", "remove it and add the preset again")
        } else if code == OLD_CALCULATOR_CODE {
            ("Calculator", "an expression such as 9 ** 9 ** 9 keeps computing for hours", "remove it, the preset is gone")
        } else {
            return None;
        };
        Some(format!("Tool “{}” has an older, unsafe version of “{preset}” ({risk}): {fix}", self.name))
    }

    /// Problems of the tool options (same texts as `graphelier_run.py` `tool_problems`).
    pub fn option_problems(&self) -> Vec<String> {
        let mut out = vec![];
        let names: Option<Vec<String>> = crate::toolparams::parse(&self.params).map(|rows| rows.into_iter().map(|r| r.name.trim().to_string()).collect());
        for (n, d) in &self.arg_docs {
            let n = n.trim();
            if n.is_empty() || d.trim().is_empty() {
                continue;
            }
            match &names {
                Some(names) if !names.iter().any(|x| x == n) => out.push(format!("Tool “{}”: describes “{n}”, which is not one of its parameters", self.name)),
                None => out.push(format!("Tool “{}”: parameter descriptions need a plain parameter list (no *args, **kwargs, / or *)", self.name)),
                _ => {}
            }
        }
        if self.reads_state && names.as_ref().is_some_and(|v| v.iter().any(|x| x == "state")) {
            out.push(format!("Tool “{}”: reads the workflow state, so a parameter cannot be named “state”", self.name));
        }
        for k in self.write_keys() {
            if !is_py_ident(&k) {
                out.push(format!("Tool “{}”: writes “{k}”, which is not a valid Python name", self.name));
            } else if k == "messages" {
                out.push(format!("Tool “{}”: cannot write “messages”, the node that runs it does", self.name));
            }
        }
        out.dedup();
        out
    }
}

/// Where a workflow's copy of a tool came from: the library entry, its revision and the hash of the content as it
/// was taken (what the copy is compared with to tell whether it was edited since).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOrigin {
    pub library: String,
    pub version: u32,
    pub hash: String,
}

impl ToolOrigin {
    /// The copy is of one of Graphelier's own templates, not of a tool in the user's library.
    pub fn is_starter(&self) -> bool {
        crate::brand::starter_name(&self.library).is_some()
    }
}

/// Largest `recursion_limit` a workflow may set: the runtime (`tools/graphelier_run.py`) clamps to the same bound.
pub const MAX_RECURSION_LIMIT: u32 = 10_000;

/// Graph-level options.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Compile with an in-memory checkpointer (needed for human input, breakpoints and memory).
    pub checkpointer: bool,
    /// Maximum supersteps per run (LangGraph's `recursion_limit`); guards loops. Between 1 and
    /// `MAX_RECURSION_LIMIT`, the range `tools/graphelier_run.py` accepts.
    pub recursion_limit: u32,
    /// Most tasks (parallel branches, fan-out copies) a run works on at the same time (LangGraph's `max_concurrency`).
    /// 0 = not set here: `GRAPHLR_MAX_CONCURRENCY`, and no limit without it. At most `MAX_RECURSION_LIMIT`.
    pub max_concurrency: u32,
    /// Free-form description, written to the module docstring.
    pub description: String,
    /// Model for agents and LLM routers that don't set their own (see `DEFAULT_MODEL_SPEC`).
    pub default_model: String,
    /// Package mode (phase 5): tools that came from the tool library are imported from the `graphelier_tools` package
    /// (`pip install graphelier-tools`, or built by Graphelier and put on `PYTHONPATH` for local runs) instead of being written
    /// into the code. Saved as `"tool_source": "package"`; absent means the code is embedded.
    pub package_tools: bool,
    /// The canvas flows left to right (inputs on the left of a card, outputs on the right) instead of top to bottom.
    /// Only the drawing: it changes nothing in the code. Saved as `"layout": "left-to-right"`; absent means top to bottom.
    pub left_to_right: bool,
    /// The workflow's own version, as its author writes it (e.g. "1.2.0"), shown beside its name on the canvas. Saved as `version` in the
    /// settings; absent = none. Not the format version at the top of the file.
    pub version: String,
    /// State key the Run tab's chat writes the request into (saved as `chat_input`; empty = `runreport::input_key`).
    pub chat_input: String,
    /// State key the chat shows as the final output (saved as `chat_output`; empty = `runreport::final_output`).
    pub chat_output: String,
    /// What the chat remembers between messages (saved as `chat_memory`; empty = `runreport::memory_key`,
    /// `off`, or the state key that receives the earlier requests and answers).
    pub chat_memory: String,
    /// A file in the project folder (for example `AGENTS.md`) whose text follows the system prompt of every agent and
    /// Model node. Read when the workflow runs, never by the editor. Empty uses `LLM_SHARED_PROMPT_FILE`.
    pub shared_prompt_file: String,
    /// Typed instructions put after the file's text, at the end of the system prompt.
    pub shared_prompt: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            checkpointer: false,
            recursion_limit: 25,
            max_concurrency: 0,
            description: String::new(),
            default_model: DEFAULT_MODEL_SPEC.into(),
            package_tools: false,
            left_to_right: false,
            version: String::new(),
            chat_input: String::new(),
            chat_output: String::new(),
            chat_memory: String::new(),
            shared_prompt_file: String::new(),
            shared_prompt: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub kind: Kind,
    /// Editable display name.
    pub name: String,
    /// Code identifier: the function and LangGraph node name. Editable for nodes created in Graphelier.
    pub ident: String,
    /// Top-left of the card in canvas ("world") coordinates.
    pub pos: Pos2,
    pub rules: Vec<Rule>,
    pub cfg: NodeCfg,
}

impl Node {
    /// An Update-state node with branches: it sets its keys and picks the next node in one step (`Command(update=..,
    /// goto=..)`), one output port per branch, the last branch the default.
    pub fn commands(&self) -> bool {
        self.kind == Kind::UpdateState && !self.rules.is_empty()
    }

    /// A Tool node that picks where the run goes itself (`cfg.goto_code`).
    pub fn code_routes(&self) -> bool {
        self.kind == Kind::Tool && self.cfg.goto_code
    }

    /// An LLM router that hands each branch it uses one or more tasks (`cfg.router_send`).
    pub fn sends_tasks(&self) -> bool {
        self.kind == Kind::Conditional && self.cfg.llm_router && !self.cfg.router_send.trim().is_empty()
    }

    /// An LLM router that can take several branches in one step.
    pub fn picks_many(&self) -> bool {
        self.sends_tasks() || (self.kind == Kind::Conditional && self.cfg.llm_router && self.cfg.router_multi)
    }

    /// A rule router in "for each item" mode: its first branch runs once per item of `cfg.map_over` (LangGraph `Send`).
    pub fn maps(&self) -> bool {
        self.kind == Kind::Conditional && !self.cfg.llm_router && !self.cfg.map_over.trim().is_empty()
    }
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
    /// Environment variables for this workflow's runs (override the global ones).
    pub env: Vec<EnvVar>,
    /// MCP servers agents may take tools from (`mcp:<name>` in an agent's tools).
    pub mcp_servers: Vec<crate::mcp::McpServer>,
    /// The folder the workflow was read from or saved to (not saved): subgraph paths are relative to it.
    pub base_dir: Option<std::path::PathBuf>,
    /// Set when the graph was imported from Python; lets Export patch the original source.
    pub provenance: Option<Box<Provenance>>,
    /// The file of a Functional API import, which has no provenance (not saved, and edits never change it).
    pub original: Option<std::sync::Arc<crate::importer::Original>>,
}

/// Everything an edit can change in a `Graph`, for undo / redo (`undo.rs`). `provenance` is left out: edits never change
/// it (the imported source is only read), and it can be large.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    next_id: NodeId,
    state_fields: Vec<(String, String)>,
    tools: Vec<ToolDef>,
    settings: Settings,
    env: Vec<EnvVar>,
    mcp_servers: Vec<crate::mcp::McpServer>,
}

impl Graph {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            next_id: self.next_id,
            state_fields: self.state_fields.clone(),
            tools: self.tools.clone(),
            settings: self.settings.clone(),
            env: self.env.clone(),
            mcp_servers: self.mcp_servers.clone(),
        }
    }

    /// A copy of what a run needs (nodes, edges, state, tools, settings, environment, MCP servers); no provenance.
    pub fn clone_for_run(&self) -> Graph {
        let mut g = Graph::default();
        g.restore(self.snapshot());
        g.base_dir = self.base_dir.clone();
        g
    }

    /// Whether the graph still equals `s` (compares in place, no copy).
    pub fn matches(&self, s: &Snapshot) -> bool {
        self.nodes == s.nodes
            && self.edges == s.edges
            && self.state_fields == s.state_fields
            && self.tools == s.tools
            && self.settings == s.settings
            && self.env == s.env
            && self.mcp_servers == s.mcp_servers
    }

    /// Puts the graph back to `s`; the provenance stays. `next_id` never goes down, so a node added after an undo gets
    /// a new id, not the id of the node that was undone (run badges and provenance are keyed by id).
    pub fn restore(&mut self, s: Snapshot) {
        self.nodes = s.nodes;
        self.edges = s.edges;
        self.next_id = self.next_id.max(s.next_id);
        self.state_fields = s.state_fields;
        self.tools = s.tools;
        self.settings = s.settings;
        self.env = s.env;
        self.mcp_servers = s.mcp_servers;
    }
}

const PY_RESERVED: [&str; 40] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
    "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "state", "print", "tool", "app", "graph",
];

/// Type text for the `messages` field (LangGraph's message list reducer).
/// What LangChain's `PIIMiddleware` detects and does (`graphelier_run.py` has the same lists).
pub const PII_TYPES: [&str; 5] = ["email", "credit_card", "ip", "mac_address", "url"];
pub const PII_STRATEGIES: [&str; 4] = ["redact", "mask", "hash", "block"];

/// LangGraph's managed value: reading `state.remaining_steps` declares it with this type.
pub const REMAINING_STEPS: (&str, &str) = ("remaining_steps", "RemainingSteps");

pub const MESSAGES_TYPE: &str = "Annotated[list[AnyMessage], add_messages]";
/// `messages` in generated code where nodes side by side trim it: a reducer that lets a message be removed twice.
pub const TOLERANT_MESSAGES_TYPE: &str = "Annotated[list[AnyMessage], _add_messages]";

pub fn is_py_ident(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !PY_RESERVED[..35].contains(&s)
}

/// Names a state field's type may use, next to `operator.<name>`: what the runtime (`graphelier_run.TYPE_NAMES`) knows.
const TYPE_NAMES: [&str; 24] = ["str", "int", "float", "bool", "bytes", "list", "dict", "set", "tuple", "frozenset", "object", "None", "Any", "Optional", "Union", "List", "Dict", "Sequence", "Literal", "Tuple", "Set", "Callable", "AnyMessage", "RemainingSteps"];

/// Is `t` plainly a type? A state type is Python that runs when the graph is built, so it may hold names, `[..]`,
/// `|` and constants, never a call. A string is only allowed where typing does not evaluate it: in `Literal[..]` and
/// as the extra text of `Annotated[type, ..]` (anywhere else it is a forward reference, which is evaluated). The same
/// rule as `graphelier_run.type_allowed`.
pub fn type_allowed(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() {
        return true;
    }
    let mut p = TypeText { s: t.as_bytes(), i: 0, depth: 0 };
    p.union(false) && p.peek().is_none()
}

struct TypeText<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl TypeText<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        let found = self.peek() == Some(c);
        self.i += usize::from(found);
        found
    }

    fn word(&mut self) -> String {
        self.peek();
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[from..self.i]).into_owned()
    }

    fn union(&mut self, text_ok: bool) -> bool {
        if !self.atom(text_ok) {
            return false;
        }
        while self.eat(b'|') {
            if !self.atom(text_ok) {
                return false;
            }
        }
        true
    }

    /// `items` up to `close`, a trailing comma allowed; `text_ok` says for each whether it may be a string.
    fn items(&mut self, close: u8, text_ok: impl Fn(usize) -> bool) -> bool {
        self.depth += 1;
        let mut n = 0;
        let ok = loop {
            if self.depth > 32 {
                break false;
            }
            if self.eat(close) {
                break true;
            }
            if !self.union(text_ok(n)) {
                break false;
            }
            n += 1;
            if !self.eat(b',') {
                break self.eat(close);
            }
        };
        self.depth -= 1;
        ok
    }

    fn atom(&mut self, text_ok: bool) -> bool {
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.i += 1;
                while let Some(&c) = self.s.get(self.i) {
                    self.i += 1;
                    match c {
                        b'\\' => return false,
                        c if c == q => return text_ok,
                        _ => {}
                    }
                }
                false
            }
            Some(b'[') => {
                self.i += 1;
                self.items(b']', |_| text_ok)
            }
            Some(c) if c.is_ascii_digit() || c == b'-' => {
                self.i += 1;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                    self.i += 1;
                }
                true
            }
            Some(b'.') => {
                let dots = self.s[self.i..].starts_with(b"...");
                self.i += 3;
                dots
            }
            _ => {
                let name = self.word();
                if name == "operator" {
                    if !self.eat(b'.') || !self.word().starts_with(|c: char| c.is_ascii_alphabetic()) {
                        return false;
                    }
                } else if !(TYPE_NAMES.contains(&name.as_str()) || matches!(name.as_str(), "Annotated" | "add_messages" | "True" | "False")) {
                    return false;
                }
                if !self.eat(b'[') {
                    return true;
                }
                match name.as_str() {
                    "Literal" => self.items(b']', |_| true),
                    "Annotated" => self.items(b']', |i| i > 0),
                    _ => self.items(b']', |_| false),
                }
            }
        }
    }
}

/// The value type of a state field: `Annotated[int, operator.add]` -> `int` (the first argument), anything else as is.
pub fn base_type(t: &str) -> &str {
    let t = t.trim();
    let Some(inner) = t.strip_prefix("Annotated[").and_then(|r| r.strip_suffix(']')) else { return t };
    let mut depth = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            ',' if depth == 0 => return inner[..i].trim(),
            _ => {}
        }
    }
    inner.trim()
}

/// The state keys every `return {...}` of a tool's `code` (a function body) names: those the node certainly writes.
/// A `return` of anything else (a variable, a call) could be any keys, so then none are known. Returns of functions
/// defined inside the code are not the node's. `tools/graphelier_run.py` `returned_keys` is the same rule.
pub fn returned_keys(code: &str) -> Vec<String> {
    use crate::pysrc::{lex, logical_lines, parse_expr, Expr, Tok};
    let toks = lex(code);
    let mut known: Option<Vec<String>> = None;
    let mut inner: Option<usize> = None; // the indent of a nested def / class whose body is being skipped
    for line in logical_lines(code, &toks) {
        if inner.is_some_and(|i| line.indent > i) {
            continue;
        }
        let nested = matches!(line.first_name(), Some("def" | "class" | "async" | "@"));
        inner = nested.then_some(line.indent).filter(|_| line.first_name() != Some("async") || line.toks.get(1).is_some_and(|t| t.tok == Tok::Name("def".into())));
        if inner.is_some() {
            continue;
        }
        let Some(at) = line.toks.iter().position(|t| t.tok == Tok::Name("return".into())) else { continue };
        let rest = &line.toks[at + 1..];
        let end = rest.iter().position(|t| t.tok == Tok::Op(";")).unwrap_or(rest.len());
        let keys: Vec<String> = match parse_expr(code, &rest[..end]) {
            Some(Expr::Dict(pairs)) => pairs.into_iter().filter_map(|(k, _)| if let Expr::Str(k) = k { Some(k) } else { None }).collect(),
            // `return {}` parses as an empty dict; a bare `return` writes nothing either
            None => vec![],
            _ => return vec![],
        };
        match &mut known {
            None => known = Some(keys),
            Some(all) => all.retain(|k| keys.contains(k)),
        }
    }
    known.unwrap_or_default()
}

/// Whether a state field's type has a reducer (`Annotated[type, reducer]`): several nodes may then write it in one step.
pub fn has_reducer(t: &str) -> bool {
    let t = t.trim();
    t.starts_with("Annotated[") && base_type(t) != t.trim_start_matches("Annotated[").trim_end_matches(']').trim()
}

/// A shared instructions file is named relative to the project folder (`graphelier_run.py` `problems_of` has the same text).
pub fn shared_file_issue(path: &str) -> Option<String> {
    let p = path.trim().replace('\\', "/");
    let outside = p.starts_with('/') || p.get(1..2) == Some(":") || p.split('/').any(|s| s == "..");
    outside.then(|| format!("The shared instructions file must be a path inside the project folder, not “{}”", path.trim()))
}

/// Whether what follows `state.` calls the state's `get` method.
pub fn is_get_call(after: &str) -> bool {
    after.starts_with("get(")
}

/// The key in `get("key"..`, when it is written out.
fn key_of_get(after: &str) -> Option<&str> {
    let arg = after.strip_prefix("get(")?.trim_start();
    let quote = arg.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (key, _) = arg[1..].split_once(quote)?;
    is_py_ident(key).then_some(key)
}

/// Distinct `state.<key>` and `state.get("<key>")` references in `text` (rule expressions and `{state.key}` placeholders).
pub fn state_refs(text: &str) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("state.") {
        let boundary_ok = i == 0 || !rest[..i].chars().last().is_some_and(|c| c == '_' || c.is_alphanumeric() || c == '.');
        rest = &rest[i + 6..];
        if !boundary_ok {
            continue;
        }
        let key: String = if is_get_call(rest) {
            key_of_get(rest).unwrap_or_default().to_string()
        } else {
            rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
        };
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// What is wrong with a rule condition or update value written in the inspector, when Graphelier can tell without
/// Python: empty, unbalanced brackets, an unterminated string, a statement (`x = 1`, two lines) instead of one
/// expression. `None` does not prove it is valid Python; the runtime compiles it before a run (`graphelier_run.py validate`).
pub fn expr_problem(expr: &str) -> Option<&'static str> {
    let e = expr.trim();
    if e.is_empty() {
        return Some("the condition is empty");
    }
    let cs: Vec<char> = e.chars().collect();
    let mut stack: Vec<char> = vec![];
    let mut i = 0;
    while i < cs.len() {
        let ch = cs[i];
        match ch {
            '"' | '\'' => {
                let triple = cs.get(i + 1) == Some(&ch) && cs.get(i + 2) == Some(&ch);
                let q = if triple { 3 } else { 1 };
                i += q;
                loop {
                    match cs.get(i) {
                        None => return Some("a string is not closed"),
                        Some('\\') => i += 2,
                        Some('\n') if !triple => return Some("a string is not closed"),
                        Some(&x) if x == ch && (!triple || (cs.get(i + 1) == Some(&ch) && cs.get(i + 2) == Some(&ch))) => {
                            i += q;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                continue;
            }
            '#' => return Some("a comment (#) is not allowed here"),
            '(' | '[' | '{' => stack.push(ch),
            ')' | ']' | '}' => {
                let open = match ch {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.pop() != Some(open) {
                    return Some("brackets do not match");
                }
            }
            '\n' | ';' if stack.is_empty() => return Some("write one expression, not several statements"),
            '=' if stack.is_empty() => {
                let prev = if i > 0 { cs[i - 1] } else { ' ' };
                let next = cs.get(i + 1).copied().unwrap_or(' ');
                if !matches!(prev, '=' | '!' | '<' | '>' | ':') && next != '=' {
                    return Some("“=” assigns; use “==” to compare");
                }
            }
            _ => {}
        }
        i += 1;
    }
    if !stack.is_empty() {
        return Some("a bracket is not closed");
    }
    None
}

/// Whether `expr` does arithmetic with a number (`state.n + 1`, `state.total * 2`).
fn is_arithmetic(expr: &str) -> bool {
    let e = expr.trim();
    !e.starts_with(['"', '\'']) && e.contains(|c: char| c.is_ascii_digit()) && e.contains(['+', '-', '*', '/', '%'])
}

/// A best-guess Python type for the value of an expression (used for keys Graphelier adds by itself;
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

/// The canvas grid: card centres sit on it.
pub const GRID: f32 = 16.0;
/// Lines and ports sit on this one, as parallel lines are closer together than `GRID`.
pub const HALF_GRID: f32 = GRID / 2.0;

/// `v` moved to the nearest multiple of `step`.
pub fn snapped(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

/// Horizontal offsets (from the card centre) for `n` ports on a card `width` wide. Spacing is about
/// 72 px but tightens so that many branches still fit inside the card. They are on the grid, so that a card can
/// stand straight under a port; on the half grid where that would bring two ports too close to grab one; and where
/// they stand when even that puts two on one spot.
pub fn port_offsets(n: usize, width: f32) -> Vec<f32> {
    let step = if n > 1 {
        72.0_f32.min((width - 28.0) / (n as f32 - 1.0))
    } else {
        0.0
    };
    let even: Vec<f32> = (0..n).map(|i| (i as f32 - (n as f32 - 1.0) / 2.0) * step).collect();
    for (grid, room) in [(GRID, 24.0), (HALF_GRID, HALF_GRID)] {
        let on: Vec<f32> = even.iter().map(|&v| snapped(v, grid)).collect();
        if on.windows(2).all(|w| w[1] - w[0] >= room) {
            return on;
        }
    }
    even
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
            Kind::UpdateState if n.commands() => n.rules.len(),
            _ => 1,
        }
    }

    pub fn out_port(&self, id: NodeId, port: usize) -> Option<Pos2> {
        let n = self.node(id)?;
        self.port_on(n, self.output_count(n), port, true)
    }

    pub fn in_port(&self, id: NodeId, port: usize) -> Option<Pos2> {
        let n = self.node(id)?;
        self.port_on(n, n.kind.inputs(), port, false)
    }

    /// Where port `port` of `count` sits: along the bottom (out) or top (in) edge of the card, or along the right or
    /// left edge when the canvas flows left to right.
    fn port_on(&self, n: &Node, count: usize, port: usize, out: bool) -> Option<Pos2> {
        let r = Rect::from_min_size(n.pos, n.kind.size());
        Some(if self.settings.left_to_right {
            let off = port_offsets(count, r.height()).get(port).copied()?;
            pos2(if out { r.right() } else { r.left() }, r.center().y + off)
        } else {
            let off = port_offsets(count, r.width()).get(port).copied()?;
            pos2(r.center().x + off, if out { r.bottom() } else { r.top() })
        })
    }

    /// Insert a node that already has an id (project loading); later ids stay unique.
    pub fn restore_node(&mut self, node: Node) {
        self.next_id = self.next_id.max(node.id);
        self.nodes.push(node);
    }

    /// The highest node id given out so far.
    pub fn last_id(&self) -> NodeId {
        self.next_id
    }

    /// Give the nodes these ids, one each in node order, with the edges following. `used` is the highest id that was
    /// given out before: nodes added from now on get higher ones.
    pub fn set_ids(&mut self, ids: &[NodeId], used: NodeId) {
        let new: std::collections::HashMap<NodeId, NodeId> = self.nodes.iter().map(|n| n.id).zip(ids.iter().copied()).collect();
        for e in &mut self.edges {
            (e.from, e.to) = (new.get(&e.from).copied().unwrap_or(e.from), new.get(&e.to).copied().unwrap_or(e.to));
        }
        for (n, id) in self.nodes.iter_mut().zip(ids) {
            n.id = *id;
        }
        self.next_id = ids.iter().copied().fold(used, NodeId::max);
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
        // whatever the case: a node's files are named after it, and `Plan.py` is `plan.py` on macOS and Windows
        let taken = |s: &str| self.nodes.iter().any(|n| Some(n.id) != except && n.ident.eq_ignore_ascii_case(s));
        let mut name = base.to_string();
        let mut k = 2;
        while taken(&name) {
            name = format!("{base}_{k}");
            k += 1;
        }
        name
    }

    /// Whether the node's code lives in the imported Python source (so Graphelier must not rewrite it).
    pub fn is_imported(&self, id: NodeId) -> bool {
        self.provenance
            .as_ref()
            .is_some_and(|p| p.nodes.contains_key(&id) || p.routers.contains_key(&id))
    }

    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.retain(|n| n.id != id);
        self.edges.retain(|e| e.from != id && e.to != id);
    }

    /// Whether any line on the canvas starts or ends at `id`: an edge, a handoff or an "asks" line.
    pub fn has_lines(&self, id: NodeId) -> bool {
        let Some(node) = self.node(id) else { return false };
        let names = |n: &Node, ident: &str| n.cfg.handoffs.iter().chain(&n.cfg.subagents).any(|s| s.trim() == ident);
        self.edges.iter().any(|e| e.from == id || e.to == id)
            || self.nodes.iter().any(|o| o.id != id && (names(o, &node.ident) || names(node, &o.ident)))
    }

    /// Connect an output port to an input port. Each output port has at most one edge.
    pub fn connect(&mut self, from: NodeId, port: usize, to: NodeId, to_port: usize) -> bool {
        self.connect_with(from, port, to, to_port, false)
    }

    /// Like `connect`, but a conditional branch keeps the destinations it has: the branch then runs all of them in
    /// parallel (Shift while dropping a connection on the canvas).
    pub fn connect_also(&mut self, from: NodeId, port: usize, to: NodeId, to_port: usize) -> bool {
        self.connect_with(from, port, to, to_port, true)
    }

    /// Destinations of output `port` of `from`, in edge order (several for a branch that fans out).
    pub fn targets(&self, from: NodeId, port: usize) -> Vec<NodeId> {
        let mut out = vec![];
        for e in self.edges.iter().filter(|e| e.from == from && e.port == port && e.kind != EdgeKind::Dynamic) {
            if !out.contains(&e.to) {
                out.push(e.to);
            }
        }
        out
    }

    fn connect_with(&mut self, from: NodeId, port: usize, to: NodeId, to_port: usize, keep: bool) -> bool {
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
        // A conditional branch is re-routed unless asked to add a destination (a drop on a destination it already has
        // makes that the only one); other nodes may fan out.
        let before = self.edges.len();
        if !keep && self.node(from).is_some_and(|n| n.kind == Kind::Conditional) {
            self.edges
                .retain(|e| e == &new || !(e.from == from && e.port == port && e.kind != EdgeKind::Dynamic));
        }
        if self.edges.contains(&new) {
            return self.edges.len() != before;
        }
        self.edges.push(new);
        true
    }

    /// Insert a rule just before the default branch.
    pub fn add_rule(&mut self, id: NodeId) {
        let Some(n) = self.node_mut(id) else { return };
        if n.kind != Kind::Conditional && !n.commands() {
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

    /// Turn a rule router into a "for each item" router: list key `items` and item key `item` unless set, and exactly
    /// two branches (the first one and the default; branches in between go, with their edges). Conditions are kept, so
    /// switching back to rules restores them; map mode ignores them.
    pub fn make_map_router(&mut self, id: NodeId) {
        let Some(n) = self.node_mut(id) else { return };
        if n.kind != Kind::Conditional {
            return;
        }
        n.cfg.llm_router = false;
        if n.cfg.map_over.trim().is_empty() {
            n.cfg.map_over = "items".into();
        }
        if n.cfg.map_as.trim().is_empty() {
            n.cfg.map_as = "item".into();
        }
        if n.rules.len() < 2 {
            n.rules.insert(0, Rule { name: "each_item".into(), expr: None });
            for e in self.edges.iter_mut().filter(|e| e.from == id) {
                e.port += 1;
            }
            return;
        }
        let last = n.rules.len() - 1;
        if last > 1 {
            n.rules.drain(1..last);
            self.edges.retain(|e| !(e.from == id && (1..last).contains(&e.port)));
            for e in self.edges.iter_mut().filter(|e| e.from == id && e.port == last) {
                e.port = 1;
            }
        }
    }

    /// Whether a configured shared instructions file (`env_file`: `LLM_SHARED_PROMPT_FILE` is set) would be read.
    pub fn reads_shared_file(&self, env_file: bool) -> bool {
        (env_file || !self.settings.shared_prompt_file.trim().is_empty())
            && self.nodes.iter().any(|n| matches!(n.kind, Kind::Agent | Kind::Model) && n.cfg.shared_prompt && !self.is_imported(n.id))
    }

    /// Human-readable problems that make the graph invalid.
    pub fn issues(&self) -> Vec<String> {
        self.located_issues().into_iter().map(|(_, message)| message).collect()
    }

    /// `issues()`, each with the place it is about.
    pub fn located_issues(&self) -> Vec<(Place, String)> {
        let mut out: Vec<(Place, String)> = vec![];
        out.extend(shared_file_issue(&self.settings.shared_prompt_file).map(|m| (Place::Workflow(Part::SharedInstructions), m)));
        for n in &self.nodes {
            if !n.cfg.reasoning.is_empty() && !REASONING_LEVELS.contains(&n.cfg.reasoning.as_str()) {
                out.push((Place::Node(n.id), format!("{}: reasoning effort “{}” is not one of {}", n.name, n.cfg.reasoning, REASONING_LEVELS.join(", "))));
            }
        }
        if !self.nodes.iter().any(|n| n.kind == Kind::Start) {
            out.push((Place::Graph, "No Start node".to_string()));
        }
        if !self.nodes.iter().any(|n| n.kind == Kind::End) {
            out.push((Place::Graph, "No End node".to_string()));
        }
        for n in &self.nodes {
            let mut found = vec![];
            self.node_issues(n, &mut found);
            out.extend(found.into_iter().map(|m| (Place::Node(n.id), m)));
        }
        let mut set: Vec<String> = vec![];
        if self.provenance.is_none() {
            let mut declared: Vec<&str> = vec![];
            for (k, t) in &self.state_fields {
                let k = k.trim();
                if !type_allowed(t) {
                    set.push(format!("State field “{k}” has a type Graphelier does not accept: use types such as str, list[str], Optional[int] or Annotated[list, operator.add]"));
                }
                if !is_py_ident(k) {
                    set.push(format!("State field “{k}” is not a valid Python name"));
                }
                if declared.contains(&k) {
                    set.push(format!("Two state fields are named “{k}”"));
                }
                declared.push(k);
            }
        }
        out.extend(set.drain(..).map(|m| (Place::Workflow(Part::State), m)));
        self.parallel_write_issues(&mut out);
        out.extend(env::problems(&self.env, "Workflow").into_iter().map(|m| (Place::Workflow(Part::Variables), m)));
        let mut tool_names: Vec<&str> = vec![];
        for t in &self.tools {
            if !is_py_ident(&t.name) {
                set.push(format!("Tool “{}” is not a valid Python name", t.name));
            }
            if tool_names.contains(&t.name.as_str()) {
                set.push(format!("Two tools are named “{}”", t.name));
            }
            tool_names.push(&t.name);
            if t.description.trim().is_empty() {
                set.push(format!("Tool “{}” needs a description (the model reads it)", t.name));
            }
            set.extend(t.option_problems());
        }
        out.extend(set.drain(..).map(|m| (Place::Workflow(Part::Tools), m)));
        let mut servers: Vec<&str> = vec![];
        for m in &self.mcp_servers {
            if servers.contains(&m.name.as_str()) {
                set.push(format!("Two MCP servers are named “{}”", m.name));
            }
            servers.push(&m.name);
            set.extend(m.problems());
        }
        out.extend(set.into_iter().map(|m| (Place::Workflow(Part::McpServers), m)));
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
                    out.push((Place::Node(n.id), format!("{} can't be reached from Start", n.name)));
                }
            }
        }
        out
    }

    /// The checks of one node.
    fn node_issues(&self, n: &Node, out: &mut Vec<String>) {
        // an agent's handoff is a way in too
        let handed = self.nodes.iter().any(|a| {
            (a.kind == Kind::Agent && a.cfg.handoffs.iter().any(|h| h.trim() == n.ident)) || (!self.is_imported(a.id) && a.cfg.on_error.trim() == n.ident)
        });
        let helper = self.is_helper(n);
        if n.kind.inputs() > 0 && !self.edges.iter().any(|e| e.to == n.id) && !handed && !helper {
            out.push(format!("{} has no incoming edge", n.name));
        }
        for p in 0..if helper { 0 } else { self.output_count(n) } {
            if !self.edges.iter().any(|e| e.from == n.id && e.port == p) {
                out.push(format!("{} has an unconnected output", n.name));
                break;
            }
        }
        self.router_target_issues(n, out); // imported ones too: a new branch can lead anywhere
        if self.is_imported(n.id) || matches!(n.kind, Kind::Start | Kind::End) {
            return;
        }
        if !is_py_ident(&n.ident) {
            out.push(format!("{}: “{}” is not a valid Python name", n.name, n.ident));
        }
        if self.nodes.iter().any(|o| o.id != n.id && o.ident == n.ident) {
            out.push(format!("{}: the name “{}” is used by another node", n.name, n.ident));
        }
        match n.kind {
            Kind::Agent => {
                if self.model_of(&n.cfg.model).trim().is_empty() {
                    out.push(format!("{} has no model (set one, or a default model on the State & tools tab)", n.name));
                }
                if n.cfg.output_key.trim().is_empty() && !helper {
                    out.push(format!("{} has no output key", n.name));
                }
                for t in &n.cfg.tools {
                    if let Some(s) = crate::mcp::server_of(t) {
                        if !self.mcp_servers.iter().any(|m| m.name == s) {
                            out.push(format!("{} uses the unknown MCP server “{s}”", n.name));
                        }
                    } else if self.find_tool(t).is_none() {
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
                if n.cfg.llm_router && self.model_of(&n.cfg.router_model).trim().is_empty() {
                    out.push(format!("{} has no router model", n.name));
                }
            }
            _ => {}
        }
        if n.kind == Kind::Agent && self.is_asked(n) && !self.tool_write_keys(n).is_empty() {
            out.push(format!("{}: another agent asks it, so what its tools write to the state would be lost: remove “Writes state keys” from its tools", n.name));
        }
        self.node_key_and_rule_issues(n, out);
    }

    /// A branch goes to a node, and in LangGraph a router is not one: the graph is not built, or (`commands`) the run
    /// stops there without an error. `graphelier_run.py` `router_target_problems` has the same text.
    fn router_target_issues(&self, n: &Node, out: &mut Vec<String>) {
        if n.kind != Kind::Conditional && !n.commands() {
            return;
        }
        for (port, r) in n.rules.iter().enumerate() {
            for t in self.targets(n.id, port).into_iter().filter_map(|t| self.node(t)).filter(|t| t.kind == Kind::Conditional) {
                out.push(format!("{}: branch “{}” goes straight to “{}”, which is a {} (put a node between them, for example a Merge)", n.name, r.name, t.name, t.kind.label()));
            }
        }
    }

    /// The state keys a node built in Graphelier writes, as far as Graphelier can tell (a tool's code: `returned_keys`).
    pub fn node_writes(&self, n: &Node) -> Vec<String> {
        if self.is_imported(n.id) || self.is_helper(n) {
            return vec![];
        }
        let c = &n.cfg;
        let mut out: Vec<String> = match n.kind {
            Kind::Agent => {
                let mut v = vec![c.output_key.trim().to_string()];
                if c.use_history {
                    v.push("messages".into());
                }
                if c.resume {
                    v.push(conversation_key(&n.ident));
                }
                v
            }
            Kind::Model => vec![c.output_key.trim().to_string(), "messages".into()],
            Kind::ToolNode => vec!["messages".into()],
            Kind::Human => vec![c.answer_key.trim().to_string()],
            Kind::Subgraph => c.subgraph_outputs.iter().map(|(k, _)| k.trim().to_string()).collect(),
            Kind::UpdateState => c.updates.iter().map(|(k, _)| k.trim().to_string()).collect(),
            Kind::Tool => returned_keys(&c.code),
            _ => vec![],
        };
        if matches!(n.kind, Kind::Agent | Kind::ToolNode) {
            out.extend(self.tool_write_keys(n));
        }
        if !c.on_error.trim().is_empty() {
            out.push(error_key_of(c));
        }
        out.retain(|k| !k.is_empty());
        out.dedup();
        out
    }

    /// The state keys the tools of `n` may write (`ToolDef::writes`).
    pub fn tool_write_keys(&self, n: &Node) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for k in n.cfg.tools.iter().filter_map(|t| self.find_tool(t)).flat_map(|t| t.write_keys()) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
        out
    }

    /// Checks of a map router (`Node::maps`): its keys, its two branches, and that what its workers write can take
    /// one write per item (a reducer). `tools/graphelier_run.py` `map_problems` has the same rules and texts.
    fn map_issues(&self, n: &Node, out: &mut Vec<String>) {
        let (list, item) = (n.cfg.map_over.trim(), n.cfg.map_as.trim());
        for (what, k) in [("list key", list), ("item key", item)] {
            if k.is_empty() {
                out.push(format!("{}: the {what} is empty", n.name));
            } else if !is_py_ident(k) {
                out.push(format!("{}: {what} “{k}” is not a valid Python name", n.name));
            }
        }
        if !n.cfg.map_payload.trim().is_empty() {
            if let Some(problem) = expr_problem(&n.cfg.map_payload) {
                out.push(format!("{}: the worker input is not a Python expression: {problem}", n.name));
            }
        }
        if !item.is_empty() && item == list {
            out.push(format!("{}: the item key must differ from the list key “{list}”", n.name));
        }
        if n.rules.len() != 2 {
            out.push(format!("{}: a “for each item” router has two branches: each item, then the default for an empty list", n.name));
            return;
        }
        if self.targets(n.id, 1).len() > 1 {
            out.push(format!("{}: the branch for an empty list can go to one node only", n.name));
        }
        let types = self.all_state_fields();
        for t in self.targets(n.id, 0) {
            let Some(w) = self.node(t) else { continue };
            if w.kind == Kind::End {
                out.push(format!("{}: each item has to go to a node, not to End", n.name));
                continue;
            }
            for k in self.node_writes(w) {
                if !types.iter().any(|(f, ty)| f == &k && has_reducer(ty)) {
                    out.push(format!(
                        "“{}” runs once per item of “{list}”, in parallel, and writes “{k}”: give “{k}” a reducer on State & tools (for example “list (each node appends)”)",
                        w.name
                    ));
                }
            }
        }
    }

    /// LangGraph runs the targets of a fan-out (a node with edges to several nodes) in the same step, and their
    /// successors in step after step. This follows every fan-out step by step (a join target waits for all its sources; a
    /// router's destinations stay on the router's branch, as only one of them runs) and returns each key two nodes of
    /// different branches write in the same step, with their positions in `nodes`. `tools/graphelier_run.py` `_side_by_side`
    /// is the same walk.
    fn side_by_side(&self) -> Vec<(String, usize, usize)> {
        let index = |id: NodeId| self.nodes.iter().position(|n| n.id == id).unwrap_or(usize::MAX);
        let mut seen: Vec<(String, usize, usize)> = vec![];
        for src in &self.nodes {
            let mut by_port: Vec<(usize, Vec<NodeId>)> = vec![];
            // a node whose code picks the way: which of its edges run together is unknown
            for e in self.edges.iter().filter(|e| e.from == src.id && e.kind != EdgeKind::Dynamic && !src.code_routes()) {
                // a router that can take several branches: all their nodes can run side by side
                let port = if src.picks_many() { 0 } else { e.port };
                match by_port.iter_mut().find(|(p, _)| *p == port) {
                    Some((_, v)) if !v.contains(&e.to) => v.push(e.to),
                    Some(_) => {}
                    None => by_port.push((port, vec![e.to])),
                }
            }
            for (_, targets) in by_port.into_iter().filter(|(_, v)| v.len() > 1) {
                // (node, branch): the branch is the fan-out target it came from; usize::MAX after a join
                let mut frontier: Vec<(NodeId, usize)> = targets.iter().enumerate().map(|(b, &t)| (t, b)).collect();
                for _ in 0..self.nodes.len() {
                    let mut writers: Vec<(String, usize, usize)> = vec![]; // (key, node index, branch)
                    for &(id, branch) in &frontier {
                        let Some(n) = self.node(id) else { continue };
                        for k in self.node_writes(n) {
                            writers.push((k, index(id), branch));
                        }
                    }
                    for (i, (k, a, ba)) in writers.iter().enumerate() {
                        for (k2, b, bb) in &writers[i + 1..] {
                            if k == k2 && a != b && ba != bb {
                                let (a, b) = ((*a).min(*b), (*a).max(*b));
                                if !seen.iter().any(|(sk, sa, sb)| sk == k && *sa == a && *sb == b) {
                                    seen.push((k.clone(), a, b));
                                }
                            }
                        }
                    }
                    let mut next: Vec<(NodeId, usize)> = vec![];
                    for &(id, branch) in &frontier {
                        if self.node(id).is_some_and(|n| n.kind == Kind::End) {
                            continue;
                        }
                        for e in self.edges.iter().filter(|e| e.from == id && e.kind != EdgeKind::Dynamic) {
                            let step = (e.to, if e.kind == EdgeKind::Join { usize::MAX } else { branch });
                            if !next.contains(&step) {
                                next.push(step);
                            }
                        }
                    }
                    if next.is_empty() {
                        break;
                    }
                    frontier = next;
                }
            }
        }
        seen.sort_by(|x, y| (x.1, x.2, &x.0).cmp(&(y.1, y.2, &y.0)));
        seen
    }

    /// Checks of a router that hands out tasks (`Node::sends_tasks`): its key, and that what its nodes write can take
    /// one write per task. `tools/graphelier_run.py` `send_problems` has the same rules and texts.
    fn send_issues(&self, n: &Node, out: &mut Vec<String>) {
        let key = n.cfg.router_send.trim();
        if !is_py_ident(key) {
            out.push(format!("{}: task key “{key}” is not a valid Python name", n.name));
        }
        let types = self.all_state_fields();
        for i in 0..n.rules.len() {
            for w in self.targets(n.id, i).iter().filter_map(|t| self.node(*t)) {
                if w.kind == Kind::End {
                    out.push(format!("{}: a task has to go to a node, not to End", n.name));
                    continue;
                }
                for k in self.node_writes(w) {
                    if !types.iter().any(|(f, ty)| f == &k && has_reducer(ty)) {
                        out.push(format!("“{}” runs once per task, in parallel, and writes “{k}”: give “{k}” a reducer on State & tools (for example “list (each node appends)”)", w.name));
                    }
                }
            }
        }
    }

    /// Whether `id` writes `messages` while another node does (side by side, or once per item of a map router). Such a
    /// node must not replace the list, which would lose the others' messages: it never summarises, and trims by removing
    /// single messages where `trims_beside_by_id`. `tools/graphelier_run.py` `_history_beside` is the same rule.
    pub fn writes_history_beside(&self, id: NodeId) -> bool {
        let messages = |n: &Node| self.node_writes(n).iter().any(|k| k == "messages");
        let sent = |m: &Node| (0..m.rules.len()).any(|i| self.targets(m.id, i).contains(&id));
        let mapped = (self.nodes.iter().filter(|n| n.maps()).any(|m| self.targets(m.id, 0).contains(&id)) || self.nodes.iter().filter(|n| n.sends_tasks()).any(sent))
            && self.node(id).is_some_and(messages);
        mapped || self.side_by_side().iter().any(|(k, a, b)| k == "messages" && (self.nodes[*a].id == id || self.nodes[*b].id == id))
    }

    /// Whether nodes writing the history side by side may trim it by removing single messages: only where Graphelier
    /// writes `State` (not for imported code) with the standard `messages` field, and no subgraph writes it beside
    /// them (a subgraph returns its whole list, which would bring removed messages back).
    pub fn trims_beside_by_id(&self) -> bool {
        self.provenance.is_none()
            && self.all_state_fields().iter().any(|(k, t)| k == "messages" && t == MESSAGES_TYPE)
            && !self.nodes.iter().any(|n| n.kind == Kind::Subgraph && self.writes_history_beside(n.id))
    }

    /// Whether `State` needs `TOLERANT_MESSAGES_TYPE`: some node that can trim writes the history beside another.
    pub fn needs_tolerant_history(&self) -> bool {
        let trims = |n: &Node| n.kind == Kind::Model || (n.kind == Kind::Agent && n.cfg.use_history);
        self.trims_beside_by_id() && self.nodes.iter().any(|n| trims(n) && self.writes_history_beside(n.id))
    }

    /// Two nodes on different branches that write one key in the same step make LangGraph stop with `InvalidUpdateError`
    /// unless the key has a reducer; and one that summarises the message history (or trims it where it cannot remove
    /// single messages) would lose the other's messages.
    /// `tools/graphelier_run.py` `parallel_write_problems` has the same rules and texts.
    fn parallel_write_issues(&self, out: &mut Vec<(Place, String)>) {
        let types = self.all_state_fields();
        let reduced = |k: &str| types.iter().any(|(f, t)| f == k && has_reducer(t));
        for n in &self.nodes {
            let limited = n.cfg.keep_history > 0 || n.cfg.keep_history_tokens > 0;
            if limited && (n.kind == Kind::Model || (n.kind == Kind::Agent && n.cfg.use_history)) && self.writes_history_beside(n.id) && !self.trims_beside_by_id() {
                out.push((Place::Node(n.id), format!("{}: limits the history but writes it beside another node, so trimming would lose messages: set the limit on a node that runs alone", n.name)));
            }
            if n.cfg.summarize_after > 0 && n.kind == Kind::Model && self.writes_history_beside(n.id) {
                out.push((Place::Node(n.id), format!("{}: summarises the history beside another node, so messages would be lost: set it on a node that runs alone", n.name)));
            }
        }
        for (k, a, b) in self.side_by_side() {
            if reduced(&k) {
                continue;
            }
            out.push((Place::Node(self.nodes[a].id), format!(
                "“{}” and “{}” run in parallel and both write “{k}”: give “{k}” a reducer on State & tools (for example “list (each node appends)”), or let only one of them write it",
                self.nodes[a].name, self.nodes[b].name
            )));
        }
    }

    /// Checks of a node built in Graphelier that `issues()` adds: the state keys it writes are Python names (the
    /// generated `State` class declares them), a rule-based router's default branch is last and only last
    /// (the generator returns the last branch unconditionally, so a condition there would be ignored), and
    /// its conditions and update expressions are single, complete Python expressions.
    /// `tools/graphelier_run.py` `problems_of` reports the same, with Python's own syntax check for expressions.
    fn guardrail_issues(&self, n: &Node, out: &mut Vec<String>) {
        let c = &n.cfg;
        for t in c.pii_types.iter().map(|t| t.trim()) {
            if !PII_TYPES.contains(&t) {
                out.push(format!("{}: “{t}” is not a kind of personal data Graphelier can find; use one of {}", n.name, PII_TYPES.join(", ")));
            }
        }
        let strategy = c.pii_strategy.trim();
        if !strategy.is_empty() && !PII_STRATEGIES.contains(&strategy) {
            out.push(format!("{}: “{strategy}” is not one of {}", n.name, PII_STRATEGIES.join(", ")));
        }
    }

    fn node_key_and_rule_issues(&self, n: &Node, out: &mut Vec<String>) {
        let c = &n.cfg;
        if n.code_routes() {
            // `graphelier_run.py` `goto_problems` has the same text
            let odd = |e: &Edge| e.kind == EdgeKind::Join || self.node(e.to).is_some_and(|t| t.kind == Kind::Conditional);
            if self.edges.iter().any(|e| e.from == n.id && odd(e)) {
                out.push(format!("{}: its code picks the next node, so it cannot connect to a router or a join", n.name));
            }
        }
        if n.kind == Kind::Subgraph && c.subgraph.trim().is_empty() {
            out.push(format!("{} has no subgraph project", n.name));
        }
        if n.kind == Kind::ToolNode {
            // `graphelier_run.py` `tool_node_problems` has the same texts
            if c.tools.is_empty() {
                out.push(format!("{}: has no tools to run", n.name));
            }
        }
        if n.kind.takes_tools() && n.kind != Kind::ToolNode {
            self.guardrail_issues(n, out);
        }
        // approval and fallback models: `graphelier_run.py` `approval_problems` / `fallback_problems` have the same texts
        if matches!(n.kind, Kind::Agent | Kind::ToolNode) {
            for t in c.approve_tools.iter().map(|t| t.trim()) {
                if !c.tools.iter().any(|x| x.trim() == t) {
                    out.push(format!("{}: asks for approval of “{t}”, a tool it does not use", n.name));
                }
            }
        }
        if matches!(n.kind, Kind::Agent | Kind::Model) {
            for m in c.fallback_models.iter().map(|m| m.trim()) {
                if m.is_empty() || (!m.starts_with('$') && !m.contains(':')) {
                    out.push(format!("{}: fallback model “{m}” is not provider:model or $VARIABLE", n.name));
                }
            }
        }
        let mut key = |what: &str, k: &str| {
            let k = k.trim();
            if !k.is_empty() && !is_py_ident(k) {
                out.push(format!("{}: {what} “{k}” is not a valid Python name", n.name));
            } else if k == REMAINING_STEPS.0 {
                out.push(format!("{}: {what} “{k}” is set by LangGraph and can't be written", n.name));
            }
        };
        match n.kind {
            Kind::Agent => {
                key("output key", &c.output_key);
                for k in &c.context_keys {
                    key("context key", k);
                }
                if c.top_p.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
                    out.push(format!("{}: top_p must be between 0 and 1", n.name));
                }
                out.extend(answer_field_problems(&c.answer_fields).into_iter().chain(option_problems(c)).map(|p| format!("{}: {p}", n.name)));
            }
            Kind::Model => {
                key("output key", &c.output_key);
                out.extend(option_problems(c).into_iter().map(|p| format!("{}: {p}", n.name)));
            }
            Kind::Human => key("answer key", &c.answer_key),
            Kind::UpdateState => {
                for (k, _) in &c.updates {
                    key("update key", k);
                }
            }
            Kind::Subgraph => {
                for (a, b) in c.subgraph_inputs.iter().chain(&c.subgraph_outputs) {
                    for k in [a, b] {
                        key("subgraph key", k);
                    }
                }
            }
            _ => {}
        }
        match n.kind {
            Kind::UpdateState => {
                for (k, e) in &c.updates {
                    if k.trim().is_empty() || e.trim().is_empty() {
                        continue; // an empty key is skipped, an empty value sets None
                    }
                    if let Some(p) = expr_problem(e) {
                        out.push(format!("{}: update “{}”: {p}", n.name, k.trim()));
                    }
                }
            }
            Kind::Conditional if n.rules.is_empty() => out.push(format!("{} has no branches", n.name)),
            Kind::Conditional if n.maps() => self.map_issues(n, out),
            Kind::Conditional if n.sends_tasks() => self.send_issues(n, out),
            Kind::Conditional if !c.llm_router => Self::branch_rule_issues(n, out),
            Kind::Agent => {
                self.handoff_issues(n, out);
                self.subagent_issues(n, out);
            }
            _ => {}
        }
        if !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional) {
            self.reliability_issues(n, out);
        }
        if n.commands() {
            Self::branch_rule_issues(n, out);
            if self.edges.iter().any(|e| e.from == n.id && e.kind == EdgeKind::Join) {
                out.push(format!("{}: a node that picks its next node cannot be one of the sources of a join", n.name));
            }
        }
    }

    /// The branch rules of a rule router or a routing Update-state node: conditions on every branch but the last (the
    /// default, returned unconditionally), and conditions that look like Python.
    fn branch_rule_issues(n: &Node, out: &mut Vec<String>) {
        {
            {
                let last = n.rules.len() - 1;
                for (i, r) in n.rules.iter().enumerate() {
                    match &r.expr {
                        None if i != last => out.push(format!(
                            "{}: branch “{}” has no condition (only the last branch, the default, may have none)",
                            n.name, r.name
                        )),
                        Some(_) if i == last => out.push(format!(
                            "{}: the last branch “{}” has a condition, but the last branch is the default and its condition is ignored",
                            n.name, r.name
                        )),
                        Some(e) => {
                            if let Some(p) = expr_problem(e) {
                                out.push(format!("{}: branch “{}”: {p}", n.name, r.name));
                            }
                        }
                        None => {}
                    }
                }
            }
        }
    }

    /// An agent's handoffs name other nodes built in Graphelier (not Start or End, not itself), each once.
    /// `tools/graphelier_run.py` `handoff_problems` has the same rules and texts.
    /// Retry, cache and error-handler settings; `graphelier_run.py` `reliability_problems` has the same texts.
    fn reliability_issues(&self, n: &Node, out: &mut Vec<String>) {
        let c = &n.cfg;
        let details = c.retry_initial > 0.0 || c.retry_backoff > 0.0 || c.retry_max_interval > 0.0 || c.retry_no_jitter || !c.retry_on.is_empty();
        if details && c.retry == 0 {
            out.push(format!("{}: retry settings are set but retry attempts is 0", n.name));
        }
        if c.retry_backoff > 0.0 && c.retry_backoff < 1.0 {
            out.push(format!("{}: retry backoff must be at least 1", n.name));
        }
        if c.retry_initial > 0.0 && c.retry_max_interval > 0.0 && c.retry_max_interval < c.retry_initial {
            out.push(format!("{}: the longest retry wait is shorter than the first one", n.name));
        }
        for e in c.retry_on.iter().map(|e| e.trim()) {
            if e.is_empty() || !e.split('.').all(is_py_ident) {
                out.push(format!("{}: retry on “{e}” is not an exception name (ValueError, module.ErrorClass)", n.name));
            }
        }
        if !c.cache && c.cache_ttl > 0 {
            out.push(format!("{}: a cache lifetime is set but caching is off", n.name));
        }
        if c.timeout > 0.0 && n.kind == Kind::Human {
            out.push(format!("{}: a timeout does not apply to a human input node", n.name));
        }
        if c.timeout > 0.0 && n.kind == Kind::ToolNode {
            out.push(format!("{}: a timeout does not apply to a tool node", n.name));
        }
        if c.code_async && n.kind != Kind::Tool {
            out.push(format!("{}: only a Python step can have async code", n.name));
        }
        let target = c.on_error.trim();
        if target.is_empty() {
            if !c.error_key.trim().is_empty() {
                out.push(format!("{}: an error key is set but no node to go on at when it fails", n.name));
            }
            return;
        }
        match self.nodes.iter().find(|t| t.ident == target) {
            None => out.push(format!("{}: on failure goes on at “{target}”, which is not a node of this workflow", n.name)),
            Some(t) if t.id == n.id => out.push(format!("{}: on failure cannot go on at itself", n.name)),
            Some(t) if matches!(t.kind, Kind::Start | Kind::Conditional) => {
                out.push(format!("{}: on failure goes on at “{target}”, which is a {} (pick a node that does work, or End)", n.name, t.kind.label()))
            }
            Some(_) => {}
        }
        let k = c.error_key.trim();
        if !k.is_empty() && !is_py_ident(k) {
            out.push(format!("{}: error key “{k}” is not a valid Python name", n.name));
        }
    }

    fn handoff_issues(&self, n: &Node, out: &mut Vec<String>) {
        let mut seen: Vec<&str> = vec![];
        for h in &n.cfg.handoffs {
            let h = h.trim();
            match self.nodes.iter().find(|t| t.ident == h) {
                _ if seen.contains(&h) => out.push(format!("{}: hands off to “{h}” twice", n.name)),
                None => out.push(format!("{}: hands off to “{h}”, which is not a node of this workflow", n.name)),
                Some(t) if t.id == n.id => out.push(format!("{}: cannot hand off to itself", n.name)),
                Some(t) if matches!(t.kind, Kind::Start | Kind::End | Kind::Conditional) => {
                    out.push(format!("{}: hands off to “{h}”, which is a {} (hand off to a node that does work)", n.name, t.kind.label()))
                }
                Some(_) => {}
            }
            seen.push(h);
        }
    }

    /// An agent of this workflow asks `n` (`NodeCfg::subagents`).
    pub fn is_asked(&self, n: &Node) -> bool {
        n.kind == Kind::Agent
            && !self.is_imported(n.id)
            && self.nodes.iter().any(|a| a.kind == Kind::Agent && !self.is_imported(a.id) && a.cfg.subagents.iter().any(|s| s.trim() == n.ident))
    }

    /// An asked agent that is not part of the graph: no edges, and no handoff or "on failure" leads to it. It exists
    /// only as a tool. `graphelier_run.py` `is_helper` is the same rule.
    pub fn is_helper(&self, n: &Node) -> bool {
        self.is_asked(n)
            && !self.edges.iter().any(|e| e.from == n.id || e.to == n.id)
            && !self.nodes.iter().any(|a| a.cfg.on_error.trim() == n.ident || (a.kind == Kind::Agent && a.cfg.handoffs.iter().any(|h| h.trim() == n.ident)))
    }

    /// `from` asks `to`, directly or through other agents.
    fn asks(&self, from: &str, to: &str, seen: &mut Vec<String>) -> bool {
        let Some(n) = self.nodes.iter().find(|n| n.kind == Kind::Agent && n.ident == from) else { return false };
        n.cfg.subagents.iter().map(|s| s.trim()).any(|s| {
            if s == to {
                return true;
            }
            if seen.iter().any(|x| x == s) {
                return false;
            }
            seen.push(s.to_string());
            self.asks(s, to, seen)
        })
    }

    /// Sub-agent mistakes of agent `n`, as a caller and as an asked agent; `graphelier_run.py` `subagent_problems` has the
    /// same rules and texts.
    fn subagent_issues(&self, n: &Node, out: &mut Vec<String>) {
        let mut seen: Vec<&str> = vec![];
        for s in n.cfg.subagents.iter().map(|s| s.trim()) {
            match self.nodes.iter().find(|t| t.ident == s) {
                _ if seen.contains(&s) => out.push(format!("{}: asks “{s}” twice", n.name)),
                None => out.push(format!("{}: asks “{s}”, which is not a node of this workflow", n.name)),
                Some(t) if t.id == n.id => out.push(format!("{}: cannot ask itself", n.name)),
                Some(t) if t.kind != Kind::Agent => out.push(format!("{}: asks “{s}”, which is not an AI agent", n.name)),
                Some(_) if self.asks(s, &n.ident, &mut vec![]) => out.push(format!("{}: asks “{s}”, which asks it back (a cycle)", n.name)),
                Some(_) => {}
            }
            if self.find_tool(&format!("ask_{s}")).is_some() {
                out.push(format!("{}: the tool “ask_{s}” has the name Graphelier gives the sub-agent “{s}”", n.name));
            }
            seen.push(s);
        }
        if !self.is_asked(n) {
            return;
        }
        let c = &n.cfg;
        if c.ask_description.trim().is_empty() {
            out.push(format!("{}: other agents ask it, so say when to ask it", n.name));
        }
        if c.handoffs.iter().any(|h| !h.trim().is_empty()) {
            out.push(format!("{}: an agent that is asked cannot hand off", n.name));
        }
        if c.approve_tools.iter().any(|t| !t.trim().is_empty()) {
            out.push(format!("{}: an agent that is asked cannot have “ask first” tools", n.name));
        }
        let settings = c.retry > 0 || c.cache || c.defer || c.timeout > 0.0 || !c.on_error.trim().is_empty() || c.pause_before || c.pause_after;
        if settings && self.is_helper(n) {
            out.push(format!("{}: retry, cache, timeout, failure and pause settings do not apply to an agent that is only asked", n.name));
        }
    }

    /// Turn an AI agent into a drawn agent loop: the node becomes the Model step (same id and name), a Conditional sends
    /// a reply that asks for tools to a new Tool node, which comes back, and the agent's own destinations follow the
    /// other branch (through a Merge when one is a router). Refused, with the reason, when the loop would silently lose
    /// a setting.
    pub fn expand_agent(&mut self, id: NodeId) -> Result<(), String> {
        let n = self.node(id).filter(|n| n.kind == Kind::Agent).ok_or("only an AI agent can be expanded")?;
        let c = &n.cfg;
        let lost = [
            (self.is_imported(id), "it is imported code"),
            (c.tools.is_empty(), "it has no tools, so there is no loop to draw"),
            (self.is_helper(n), "other agents ask it"),
            (c.handoffs.iter().any(|h| !h.trim().is_empty()), "it can hand off"),
            (c.subagents.iter().any(|h| !h.trim().is_empty()), "it asks other agents"),
            (!c.answer_fields.is_empty(), "it has a structured answer"),
            (!c.context_keys.is_empty(), "it is given extra state keys (put them in the user message as {state.key})"),
            (c.resume, "it continues its own conversation"),
            (c.keep_tool_results > 0 || c.clear_after > 0, "it clears old tool results"),
            (self.edges.iter().any(|e| e.from == id && e.kind == EdgeKind::Join), "it is one of the sources of a join"),
        ];
        if let Some((_, why)) = lost.iter().find(|(yes, _)| *yes) {
            return Err(format!("Can't expand {}: {why}", n.name));
        }
        let (pos, name) = (n.pos, n.name.clone());
        let after: Vec<(NodeId, usize)> = self.edges.iter().filter(|e| e.from == id).map(|e| (e.to, e.to_port)).collect();
        self.edges.retain(|e| e.from != id);
        let to_router = |g: &Graph, to: NodeId| g.node(to).is_some_and(|n| n.kind == Kind::Conditional);
        let routed = after.iter().any(|(to, _)| to_router(self, *to));
        // make room for the new cards
        for other in self.nodes.iter_mut().filter(|o| o.pos.y > pos.y) {
            other.pos.y += if routed { 290.0 } else { 160.0 };
        }
        let gate = self.add_node(Kind::Conditional, pos + egui::vec2(0.0, 130.0));
        let tools = self.add_node(Kind::ToolNode, pos + egui::vec2(280.0, 130.0));
        let mut moved = (vec![], vec![], 0);
        if let Some(n) = self.node_mut(id) {
            n.kind = Kind::Model;
            moved = (n.cfg.tools.clone(), std::mem::take(&mut n.cfg.approve_tools), std::mem::take(&mut n.cfg.max_tool_calls));
        }
        if let Some(n) = self.node_mut(tools) {
            n.name = format!("{name} tools");
            (n.cfg.tools, n.cfg.approve_tools, n.cfg.max_tool_calls) = moved;
        }
        if let Some(r) = self.node_mut(gate).and_then(|n| n.rules.first_mut()) {
            r.expr = Some("state.messages[-1].tool_calls".into());
        }
        self.connect(id, 0, gate, 0);
        self.connect(gate, 0, tools, 0);
        self.connect(tools, 0, id, 0);
        // a branch cannot lead straight to a router (`router_target_issues`): a Merge, which does nothing, goes between
        let between = routed.then(|| self.add_node(Kind::Merge, pos + egui::vec2(0.0, 260.0)));
        if let Some(m) = between {
            self.connect_also(gate, 1, m, 0);
        }
        for (to, to_port) in after {
            match between.filter(|_| to_router(self, to)) {
                Some(m) => self.connect(m, 0, to, to_port),
                None => self.connect_also(gate, 1, to, to_port),
            };
        }
        Ok(())
    }

    /// Give a node another Python name; the agents that ask it follow.
    pub fn set_ident(&mut self, id: NodeId, ident: String) {
        let Some(old) = self.node(id).map(|n| n.ident.clone()) else { return };
        if !old.is_empty() {
            for n in &mut self.nodes {
                for s in n.cfg.subagents.iter_mut().filter(|s| s.trim() == old) {
                    s.clone_from(&ident);
                }
            }
        }
        if let Some(n) = self.node_mut(id) {
            n.ident = ident;
        }
    }

    /// Turn an Update-state node into one that picks its next node (`on`: one default branch, keeping its edges) or back
    /// (the default branch's edges stay, the others go).
    pub fn set_commands(&mut self, id: NodeId, on: bool) {
        let Some(n) = self.node_mut(id) else { return };
        if n.kind != Kind::UpdateState || n.commands() == on {
            return;
        }
        if on {
            n.rules = vec![Rule { name: "next".into(), expr: None }];
            for e in self.edges.iter_mut().filter(|e| e.from == id) {
                e.port = 0;
            }
            return;
        }
        let last = n.rules.len() - 1;
        n.rules.clear();
        self.edges.retain(|e| e.from != id || e.port == last);
        for e in self.edges.iter_mut().filter(|e| e.from == id) {
            e.port = 0;
        }
    }

    /// The model spec an agent / router uses: its own, or the workflow default when it has none.
    pub fn model_of<'a>(&'a self, own: &'a str) -> &'a str {
        if own.trim().is_empty() {
            &self.settings.default_model
        } else {
            own
        }
    }

    /// A copy of `n` whose model fields are filled in from the workflow default (for code generation).
    pub fn resolved(&self, n: &Node) -> Node {
        let mut c = n.clone();
        c.cfg.model = self.model_of(&n.cfg.model).trim().to_string();
        c.cfg.router_model = self.model_of(&n.cfg.router_model).trim().to_string();
        c
    }

    /// Names of the variables model references read (`$VAR`), for nodes built in Graphelier.
    pub fn model_vars(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut add = |spec: &str| {
            if let Some((v, _)) = env::model_var(spec) {
                if !out.iter().any(|o| o == v) {
                    out.push(v.to_string());
                }
            }
        };
        add(&self.settings.default_model);
        for n in self.nodes.iter().filter(|n| !self.is_imported(n.id)) {
            add(&n.cfg.model);
            add(&n.cfg.router_model);
            for m in &n.cfg.fallback_models {
                add(m);
            }
        }
        out
    }

    /// Environment variables that real model calls will probably need but that are not set
    /// anywhere (workflow, global, or the environment Graphelier was started in).
    pub fn missing_env(&self, global: &[EnvVar]) -> Vec<String> {
        let merged = env::merge(global, &self.env);
        let lookup = |k: &str| merged.iter().find(|(n, _)| crate::brand::same_var(n, k)).map(|(_, v)| v.clone()).or_else(|| crate::brand::shell(k));
        let mut out: Vec<String> = vec![];
        let mut need = |spec: &str| {
            let model = env::resolve_model(spec, &lookup);
            if model.is_empty() {
                if let Some((var, _)) = env::model_var(spec) {
                    out.push(format!("{var} (the model name; no fallback is set)"));
                }
            } else if let Some(key) = env::required_key(&model) {
                if lookup(key).is_none_or(|v| v.is_empty()) && !out.iter().any(|o| o == key) {
                    out.push(key.to_string());
                }
            }
        };
        for n in self.nodes.iter().filter(|n| !self.is_imported(n.id)) {
            match n.kind {
                Kind::Agent | Kind::Model => {
                    need(self.model_of(&n.cfg.model));
                    for m in &n.cfg.fallback_models {
                        need(m);
                    }
                }
                Kind::Conditional if n.cfg.llm_router => need(self.model_of(&n.cfg.router_model)),
                _ => {}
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
                let t = if k == REMAINING_STEPS.0 { REMAINING_STEPS.1 } else { t };
                fields.push((k.to_string(), t.to_string()));
            }
        };
        // a map router's list and item first, so a prompt that reads them does not make them `str` lists
        for n in self.nodes.iter().filter(|n| n.maps() && !self.is_imported(n.id)) {
            add(&n.cfg.map_over, "list");
            add(&n.cfg.map_as, "str");
        }
        for n in self.nodes.iter().filter(|n| n.sends_tasks() && !self.is_imported(n.id)) {
            add(&n.cfg.router_send, "str");
        }
        for n in self.nodes.iter().filter(|n| matches!(n.kind, Kind::Agent | Kind::ToolNode) && !self.is_imported(n.id)) {
            for k in self.tool_write_keys(n) {
                add(&k, "str");
            }
        }
        for n in &self.nodes {
            for k in self.state_reads(n) {
                add(&k, "str");
            }
            if self.is_imported(n.id) {
                continue;
            }
            let c = &n.cfg;
            match n.kind {
                // an agent that is only asked writes nothing; what its prompts read is still state
                Kind::Agent if self.is_helper(n) => {
                    for text in [&c.prompt, &c.system_prompt] {
                        for k in state_refs(text) {
                            add(&k, "str");
                        }
                    }
                    for k in &c.context_keys {
                        add(k, "str");
                    }
                }
                Kind::Agent => {
                    add(&c.output_key, if c.answer_fields.is_empty() { "str" } else { "dict" });
                    for text in [&c.prompt, &c.system_prompt] {
                        for k in state_refs(text) {
                            add(&k, "str");
                        }
                    }
                    for k in &c.context_keys {
                        add(k, "str");
                    }
                    if c.use_history {
                        add("messages", MESSAGES_TYPE);
                    }
                    if c.resume {
                        add(&conversation_key(&n.ident), "list");
                    }
                }
                Kind::Model => {
                    add(&c.output_key, "str");
                    for text in [&c.prompt, &c.system_prompt] {
                        for k in state_refs(text) {
                            add(&k, "str");
                        }
                    }
                    add("messages", MESSAGES_TYPE);
                }
                Kind::ToolNode => add("messages", MESSAGES_TYPE),
                Kind::Human => {
                    add(&c.answer_key, "str");
                    for k in state_refs(&c.question) {
                        add(&k, "str");
                    }
                }
                Kind::Subgraph => {
                    // the keys it maps in this workflow (a key both workflows share is declared elsewhere)
                    for (_, k) in &c.subgraph_inputs {
                        add(k, "str");
                    }
                    for (k, _) in &c.subgraph_outputs {
                        add(k, "str");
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
            if !c.on_error.trim().is_empty() && !matches!(n.kind, Kind::Start | Kind::End | Kind::Conditional) {
                add(&error_key_of(c), "str");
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
            .filter(|(_, t)| t != REMAINING_STEPS.1) // LangGraph fills it in
            .map(|(k, t)| {
                let t = base_type(&t).to_string(); // `Annotated[int, operator.add]` starts at 0 like `int`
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

    /// Demo graph from the Figma frame ("Support ticket triage"). No longer shown at startup; the export, model and
    /// project tests build their fixtures from it.
    #[cfg(test)]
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
    /// Names of the nodes that write state key `key` (an agent's answer key, a human answer, an update).
    pub fn state_writers(&self, key: &str) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| !self.is_imported(n.id))
            .filter(|n| match n.kind {
                Kind::Agent => n.cfg.output_key.trim() == key,
                Kind::Human => n.cfg.answer_key.trim() == key,
                Kind::Subgraph => n.cfg.subgraph_outputs.iter().any(|(k, _)| k.trim() == key),
                Kind::UpdateState => n.cfg.updates.iter().any(|(k, _)| k.trim() == key),
                _ => false,
            })
            .map(|n| n.name.clone())
            .collect()
    }

    /// State keys an agent can take as context, each with the names of the nodes that write it: keys written
    /// by a node first (in graph order), then the rest (inputs). Chat history is not offered; the agent's own
    /// answer key is (what it said the last time round).
    pub fn context_candidates(&self, id: NodeId) -> Vec<(String, Vec<String>)> {
        let mut with: Vec<(String, Vec<String>)> = vec![];
        let mut without: Vec<(String, Vec<String>)> = vec![];
        let own = self.node(id).map(|n| n.cfg.output_key.trim().to_string()).unwrap_or_default();
        let mut keys: Vec<String> = vec![];
        for n in &self.nodes {
            if n.kind == Kind::Agent && !n.cfg.output_key.trim().is_empty() && !keys.contains(&n.cfg.output_key.trim().to_string()) {
                keys.push(n.cfg.output_key.trim().to_string());
            }
        }
        for (k, t) in self.all_state_fields() {
            if t != MESSAGES_TYPE && !keys.contains(&k) {
                keys.push(k);
            }
        }
        for k in keys {
            let writers = self.state_writers(&k);
            // a key only this node writes has nothing from an earlier step in it on the first pass, but is still
            // the answer of the previous round when the node runs in a loop
            if k == own || !writers.is_empty() {
                with.push((k, writers));
            } else {
                without.push((k, writers));
            }
        }
        with.extend(without);
        with
    }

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

/// Environment variable that tells the project tools which folder is the project directory.
pub const PROJECT_DIR_VAR: &str = "GRAPHLR_PROJECT_DIR";

impl Graph {
    /// Tool names an agent can enable.
    pub fn available_tools(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name.clone()).collect()
    }

    /// The definition behind a tool name.
    pub fn find_tool(&self, name: &str) -> Option<ToolDef> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    /// The tools an AI agent has switched on that work in the project directory (`GRAPHLR_PROJECT_DIR`),
    /// in `available_tools` order: any tool of the workflow
    /// whose code reads that variable (`GRAPHLR_PROJECT_DIR` or its old name), such as the project file tools of the "+ Add tool…" menu.
    pub fn project_dir_tools(&self) -> Vec<String> {
        self.available_tools()
            .into_iter()
            .filter(|name| self.nodes.iter().any(|n| n.kind.takes_tools() && n.cfg.tools.contains(name)))
            .filter(|name| self.find_tool(name).is_some_and(|t| t.code.contains(PROJECT_DIR_VAR) || t.code.contains("RELAY_PROJECT_DIR")))
            .collect()
    }

    /// True when an AI agent has a tool switched on that works in the project directory.
    pub fn agents_use_project_dir(&self) -> bool {
        !self.project_dir_tools().is_empty()
    }

    /// Adds the ready-made tool `preset` (a label of `ToolDef::PRESETS` or `PROJECT_PRESETS`); its name gets
    /// a number when the workflow already has a tool of that name. Returns the name used.
    pub fn add_tool_preset(&mut self, preset: &str) -> String {
        let mut t = ToolDef::preset(preset);
        t.origin = crate::tooltpl::origin_of(&t.name); // one of Graphelier's templates: the copy remembers which version it is
        let base = t.name.clone();
        let mut k = 2;
        while self.tools.iter().any(|x| x.name == t.name) {
            t.name = format!("{base}_{k}");
            k += 1;
        }
        let name = t.name.clone();
        self.tools.push(t);
        name
    }
}

impl ToolDef {
    /// Names of the ready-made tools offered by "Add tool".
    pub const PRESETS: [&'static str; 3] = ["Blank tool", "Current time", "Fetch a URL"];

    /// The ready-made tools that work on the project's files (listed after `PRESETS` in the menu).
    pub const PROJECT_PRESETS: [&'static str; 7] = crate::tooltpl::LABELS;

    /// The ready-made tools that ask the project's CodeGraph index (a third group in the menu).
    pub const CODE_PRESETS: [&'static str; 5] = crate::tooltpl::CODE_LABELS;

    pub fn preset(which: &str) -> ToolDef {
        if let Some(t) = crate::tooltpl::template(which) {
            return t;
        }
        let t = |name: &str, description: &str, params: &str, code: &str| ToolDef {
            name: name.into(),
            description: description.into(),
            params: params.into(),
            returns: "str".into(),
            code: code.into(),
            origin: None,
            ..Default::default()
        };
        match which {
            "Current time" => t(
                "current_time",
                "Get the current date and time in UTC (ISO 8601).",
                "",
                "from datetime import datetime, timezone\n\nreturn datetime.now(timezone.utc).isoformat()",
            ),
            "Fetch a URL" => t(
                "fetch_url",
                "Download a web page or API response over http or https and return the first 4000 characters (GRAPHLR_FETCH_URL_CHARS). Other URL schemes (file:, ftp:, ...) and link-local addresses (cloud metadata) are refused, redirects included.",
                "url: str",
                FETCH_URL_CODE,
            ),
            _ => t("my_tool", "Describe what this tool does and when the model should use it.", "query: str", "return query"),
        }
    }
}

const FETCH_URL_CODE: &str = r#"import ipaddress
import os
import socket
import urllib.parse
import urllib.request


def refusal(target):
    parts = urllib.parse.urlsplit(target)
    scheme = parts.scheme.lower()
    if scheme not in ("http", "https"):
        return f"only http and https URLs are allowed, not {scheme or 'a URL without a scheme'!r}: this tool does not read files"
    try:
        found = socket.getaddrinfo(parts.hostname, None) if parts.hostname else []
    except (OSError, UnicodeError):
        return None  # urlopen says what is wrong with the name
    for entry in found:
        ip = ipaddress.ip_address(entry[4][0].split("%")[0])
        ip = getattr(ip, "ipv4_mapped", None) or ip
        if ip.is_link_local or str(ip) == "fd00:ec2::254":
            return f"{parts.hostname} is a link-local address (cloud metadata), which is not allowed"
    return None


class Checked(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        why = refusal(newurl)
        if why:
            raise ValueError(f"redirect refused: {why}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


why = refusal(url.strip())
if why:
    return f"error: {why}"
try:
    with urllib.request.build_opener(Checked).open(url.strip(), timeout=10) as response:
        size = (os.environ.get("GRAPHLR_FETCH_URL_CHARS") or os.environ.get("RELAY_FETCH_URL_CHARS") or "").strip()
        return response.read(int(size) if size.isdecimal() and int(size) > 0 else 4000).decode("utf-8", "replace")
except ValueError as e:
    return f"error: {e}""#;

/// The body the "Calculator" preset had before it bounded the size of its numbers.
const OLD_CALCULATOR_CODE: &str = "import ast\nimport operator as op\n\nops = {ast.Add: op.add, ast.Sub: op.sub, ast.Mult: op.mul, ast.Div: op.truediv, ast.Pow: op.pow, ast.USub: op.neg}\n\n\ndef ev(node):\n    if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):\n        return node.value\n    if isinstance(node, ast.BinOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.left), ev(node.right))\n    if isinstance(node, ast.UnaryOp) and type(node.op) in ops:\n        return ops[type(node.op)](ev(node.operand))\n    raise ValueError(\"unsupported expression\")\n\n\nreturn str(ev(ast.parse(expression, mode=\"eval\").body))";

/// The bodies the "Fetch a URL" preset had before. A saved workflow keeps its own copy of a preset's code, so these are
/// recognised when it is opened (see `ToolDef::outdated_warning`).
const OLD_FETCH_URL_CODE: [&str; 2] = [
    "import urllib.request\n\nwith urllib.request.urlopen(url, timeout=10) as response:\n    return response.read(4000).decode(\"utf-8\", \"replace\")",
    "import urllib.parse\nimport urllib.request\n\nscheme = urllib.parse.urlsplit(url.strip()).scheme.lower()\nif scheme not in (\"http\", \"https\"):\n    return f\"error: only http and https URLs are allowed, not {scheme or 'a URL without a scheme'!r}: this tool does not read files\"\nwith urllib.request.urlopen(url.strip(), timeout=10) as response:\n    return response.read(4000).decode(\"utf-8\", \"replace\")",
];


#[cfg(test)]
pub fn map_sample() -> (Graph, NodeId, NodeId) {
    let mut g = Graph::default();
    let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
    let split = g.add_node(Kind::Conditional, pos2(0.0, 100.0));
    let end = g.add_node(Kind::End, pos2(0.0, 400.0));
    let shout = g.add_node(Kind::UpdateState, pos2(0.0, 200.0));
    let nothing = g.add_node(Kind::UpdateState, pos2(200.0, 200.0));
    for (id, name, key, value) in [(shout, "Shout", "results", "[state.doc.upper()]"), (nothing, "Nothing", "empty", "True")] {
        let n = g.node_mut(id).unwrap();
        n.name = name.into();
        n.ident = name.to_lowercase();
        n.cfg.updates = vec![(key.into(), value.into())];
    }
    {
        let n = g.node_mut(split).unwrap();
        n.name = "Split".into();
        n.ident = "split".into();
        n.cfg.map_over = "docs".into();
        n.cfg.map_as = "doc".into();
        n.rules = vec![Rule { name: "each_doc".into(), expr: None }, Rule { name: "none".into(), expr: None }];
    }
    assert!(g.connect(start, 0, split, 0) && g.connect(split, 0, shout, 0) && g.connect(split, 1, nothing, 0));
    assert!(g.connect(shout, 0, end, 0) && g.connect(nothing, 0, end, 0));
    g.state_fields = vec![("results".into(), "Annotated[list, operator.add]".into())];
    (g, split, shout)
}

/// For tests: a loop routed by `Command`. “Planner” (Update state) counts `n` up and picks the next node itself:
/// `review` when `state.n >= 3` (before its own update) -> “Reviewer” (sets `done`) -> End, else `work` -> “Worker” ->
/// back to the planner. And an agent handoff: “Writer” (agent, output `draft`) may hand off to “Editor” (agent, output
/// `edited`), which is reached only that way; both lead to End. Returns (graph, planner, writer).
#[cfg(test)]
pub fn command_sample() -> (Graph, NodeId, NodeId) {
    let mut g = Graph::default();
    let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
    let end = g.add_node(Kind::End, pos2(0.0, 500.0));
    let mut make = |kind: Kind, name: &str| {
        let id = g.add_node(kind, pos2(0.0, 100.0));
        let n = g.node_mut(id).unwrap();
        n.name = name.into();
        n.ident = name.to_lowercase();
        id
    };
    let planner = make(Kind::UpdateState, "Planner");
    let worker = make(Kind::UpdateState, "Worker");
    let reviewer = make(Kind::UpdateState, "Reviewer");
    let writer = make(Kind::Agent, "Writer");
    let editor = make(Kind::Agent, "Editor");
    g.node_mut(planner).unwrap().cfg.updates = vec![("n".into(), "state.n + 1".into())];
    g.node_mut(worker).unwrap().cfg.updates = vec![("log".into(), "state.log + \"w\"".into())];
    g.node_mut(reviewer).unwrap().cfg.updates = vec![("done".into(), "True".into())];
    g.set_commands(planner, true);
    g.add_rule(planner);
    {
        let n = g.node_mut(planner).unwrap();
        n.rules[0] = Rule { name: "review".into(), expr: Some("state.n >= 3".into()) };
        n.rules[1].name = "work".into();
    }
    for (id, key, prompt) in [(writer, "draft", "Write a line about {state.topic}. Then call transfer_to_editor."), (editor, "edited", "Polish: {state.draft}")] {
        let c = &mut g.node_mut(id).unwrap().cfg;
        c.output_key = key.into();
        c.prompt = prompt.into();
        c.model = "openai:gpt-4o-mini".into();
    }
    g.node_mut(writer).unwrap().cfg.handoffs = vec!["editor".into()];
    let (s2, ..) = (start, 0);
    assert!(g.connect(s2, 0, planner, 0) && g.connect(planner, 0, reviewer, 0) && g.connect(planner, 1, worker, 0));
    assert!(g.connect(worker, 0, planner, 0) && g.connect(reviewer, 0, writer, 0));
    assert!(g.connect(writer, 0, end, 0) && g.connect(editor, 0, end, 0));
    g.state_fields = vec![("n".into(), "int".into()), ("log".into(), "str".into()), ("done".into(), "bool".into())];
    (g, planner, writer)
}


/// The folder a subgraph path names: absolute as is, else relative to the workflow's folder (or the working folder).
/// The state key a node's error handler writes (`NodeCfg::error_key`, else `error`).
pub fn error_key_of(c: &NodeCfg) -> String {
    match c.error_key.trim() {
        "" => "error".into(),
        k => k.into(),
    }
}

pub fn subgraph_dir(base: Option<&std::path::Path>, path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path.trim());
    if p.is_absolute() {
        return p.to_path_buf();
    }
    base.map_or_else(|| std::env::current_dir().unwrap_or_default(), std::path::Path::to_path_buf).join(p)
}

/// The file that defines the workflow a subgraph path leads to: a project folder's manifest, or a single-file
/// `.graphelier.json` workflow.
pub fn subgraph_manifest(base: Option<&std::path::Path>, path: &str) -> Option<std::path::PathBuf> {
    if path.trim().is_empty() {
        return None;
    }
    let target = subgraph_dir(base, path);
    if target.is_file() {
        return target.extension().is_some_and(|e| e == "json").then_some(target);
    }
    let manifest = crate::projectdir::manifest_in(&target);
    manifest.is_file().then_some(manifest)
}

/// `picked` relative to `base` when it is inside it or next to it (`../shared/flow`), else absolute; `/` separators.
pub fn relative_to(base: Option<&std::path::Path>, picked: &std::path::Path) -> String {
    let Some(base) = base else { return picked.display().to_string() };
    let (a, b): (Vec<_>, Vec<_>) = (base.components().collect(), picked.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same == 0 || a.len() - same > 2 {
        return picked.display().to_string();
    }
    let mut parts: Vec<String> = vec!["..".into(); a.len() - same];
    parts.extend(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_choice_and_provider_arguments_are_checked() {
        let mut c = NodeCfg { tools: vec!["lookup".into()], tool_choice: "lookup".into(), model_args: r#"{"max_tokens_to_sample": 5}"#.into(), ..Default::default() };
        assert_eq!(option_problems(&c), Vec::<String>::new());
        c.tool_choice = "serch".into();
        c.model_args = r#"{"a": {"api_key": "x"}}"#.into();
        let got = option_problems(&c);
        assert!(got[0].contains("“serch”") && got[1].contains("“api_key”"), "{got:?}");
        c.model_args = "[1]".into();
        assert!(option_problems(&c)[1].contains("not a JSON object"));
    }

    #[test]
    fn nested_choice_and_optional_answer_fields_are_checked() {
        let check = |fields: &[(&str, &str)]| answer_field_problems(&fields.iter().map(|(f, t)| (f.to_string(), t.to_string(), String::new())).collect::<Vec<_>>());
        let good = [("kind", "enum:a|b?"), ("who", "object"), ("who.name", "str"), ("who.tags", "list[object]?"), ("who.tags.text", "str")];
        assert_eq!(check(&good), Vec::<String>::new());
        for (fields, expected) in [
            (vec![("who.name", "str")], "listed before it"),
            (vec![("who", "object")], "object with no fields"),
            (vec![("k", "enum:a|a")], "different, non-empty choices"),
            (vec![("k", "text")], "use one of"),
            (vec![("k", "str??")], "use one of"),
        ] {
            let got = check(&fields);
            assert!(got.iter().any(|p| p.contains(expected)), "{fields:?}: {got:?}");
        }
    }

    #[test]
    fn a_state_type_is_a_type_and_never_a_call() {
        for ok in ["", "str", "list[str]", "dict[str, Any]", "Optional[int] | None", "Annotated[list, operator.add]", "Annotated[list[AnyMessage], add_messages]", "Annotated[int, \"a note\"]", "Literal['a', \"b\", -1]", "Callable[[str, int], None]", "tuple[int, ...]"] {
            assert!(type_allowed(ok), "{ok}");
        }
        for bad in ["__import__('os')", "open", "list[\"__import__('os')\"]", "\"str\"", "Annotated[\"x()\", add_messages]", "operator.__class__", "str.mro", "int()", "[x for x in y]", "list[str]; 1", "os.system", "lambda: 1", "Literal['a'"] {
            assert!(!type_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn subgraph_paths_are_relative_to_the_workflow_folder() {
        use std::path::Path;
        let base = Path::new("/work/flows/parent");
        assert_eq!(relative_to(Some(base), Path::new("/work/flows/parent/sub/a")), "sub/a");
        assert_eq!(relative_to(Some(base), Path::new("/work/flows/child")), "../child");
        assert_eq!(relative_to(Some(base), Path::new("/work/flows/parent")), ".");
        assert_eq!(relative_to(Some(base), Path::new("/elsewhere/x")), "/elsewhere/x", "far away stays absolute");
        assert_eq!(relative_to(None, Path::new("/a/b")), "/a/b");
        assert_eq!(subgraph_dir(Some(base), "../child"), Path::new("/work/flows/parent/../child"));
        assert_eq!(subgraph_dir(Some(base), "/abs/x"), Path::new("/abs/x"));
    }

    #[test]
    fn the_recursion_limit_bound_is_the_runtimes() {
        // tools/graphelier_run.py clamps the value to this same bound (parity, AGENTS §4.2)
        let py = include_str!("../tools/graphelier_run.py");
        assert!(py.contains(&format!("min({MAX_RECURSION_LIMIT}, int(s.get(\"recursion_limit\"")), "graphelier_run.py clamps recursion_limit to {MAX_RECURSION_LIMIT}");
    }

    #[test]
    fn connecting_replaces_edge_on_same_output_port() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
        let before = g.edges.len();
        assert!(g.connect(route, 0, end, 0));
        assert_eq!(g.edges.len(), before); // replaced, not added
        // Shift-drop: the branch keeps its destination and gains one (they run in parallel)
        let other = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        assert!(g.connect_also(route, 0, other, 0));
        assert_eq!(g.edges.len(), before + 1);
        assert_eq!(g.targets(route, 0), [end, other]);
        assert!(!g.connect_also(route, 0, other, 0), "no duplicate edge");
        assert!(g.connect(route, 0, end, 0), "dropping on a destination it has drops the others");
        assert_eq!(g.targets(route, 0), [end], "a plain drop re-routes the whole branch again");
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

    fn has(g: &Graph, text: &str) -> bool {
        g.issues().iter().any(|i| i.contains(text))
    }

    #[test]
    fn state_keys_that_are_not_python_names_are_issues() {
        let mut g = Graph::sample();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        g.state_fields.push(("class".into(), "str".into()));
        g.state_fields.push(("my key".into(), "str".into()));
        g.state_fields.push(("ok_key".into(), "str".into()));
        g.state_fields.push(("ok_key".into(), "int".into()));
        let agent = g.nodes.iter().position(|n| n.kind == Kind::Agent).unwrap();
        g.nodes[agent].cfg.output_key = "2nd draft".into();
        g.nodes[agent].cfg.context_keys = vec!["for".into()];
        assert!(has(&g, "State field “class” is not a valid Python name"));
        assert!(has(&g, "State field “my key” is not a valid Python name"));
        assert!(has(&g, "Two state fields are named “ok_key”"));
        assert!(has(&g, "output key “2nd draft” is not a valid Python name"));
        assert!(has(&g, "context key “for” is not a valid Python name"));

        let up = g.add_node(Kind::UpdateState, pos2(0.0, 0.0));
        g.node_mut(up).unwrap().cfg.updates = vec![("total count".into(), "1".into()), ("".into(), "ignored".into())];
        assert!(has(&g, "update key “total count” is not a valid Python name"));
        let h = g.add_node(Kind::Human, pos2(0.0, 0.0));
        g.node_mut(h).unwrap().cfg.answer_key = "with".into();
        assert!(has(&g, "answer key “with” is not a valid Python name"));
    }

    #[test]
    fn a_router_default_must_be_the_last_branch_and_only_the_last() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().position(|n| n.ident == "route_ticket").unwrap();
        // a condition on the last branch is ignored by the generated router
        g.nodes[route].rules.last_mut().unwrap().expr = Some("state.x == 1".into());
        assert!(has(&g, "has a condition, but the last branch is the default"));
        // a branch without a condition before the end makes the later ones unreachable
        g.nodes[route].rules.last_mut().unwrap().expr = None;
        g.nodes[route].rules[0].expr = None;
        assert!(has(&g, "has no condition (only the last branch"));
        // an LLM router reads its branches as descriptions: no order or syntax rules
        g.nodes[route].cfg.llm_router = true;
        assert!(!has(&g, "has no condition"), "{:?}", g.issues());
        g.nodes[route].rules.clear();
        assert!(has(&g, "has no branches"));
    }

    #[test]
    fn broken_conditions_and_update_values_are_issues() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().position(|n| n.ident == "route_ticket").unwrap();
        for (bad, why) in [
            ("", "the condition is empty"),
            ("state.x == (1", "a bracket is not closed"),
            ("state.x == 1)", "brackets do not match"),
            ("state.x == \"high", "a string is not closed"),
            ("state.x = 1", "use “==” to compare"),
            ("a == 1; b == 2", "not several statements"),
        ] {
            g.nodes[route].rules[0].expr = Some(bad.into());
            assert!(has(&g, why), "{bad:?}: {:?}", g.issues());
        }
        for ok in [
            "state.priority == \"high\"",
            "status(state.report) == \"pass\"",
            "state.n >= 3 and state.n != 7",
            "len([x for x in state.items if x]) <= 2",
            "f(a=1, b=\"x)\") == 'it''s'",
            "(n := state.n) > 1",
            "\"\"\"a \"quoted\" word\"\"\" in state.text",
        ] {
            assert_eq!(expr_problem(ok), None, "{ok}");
        }
        g.nodes[route].rules[0].expr = Some("state.priority == \"high\"".into());
        let up = g.add_node(Kind::UpdateState, pos2(0.0, 0.0));
        g.node_mut(up).unwrap().cfg.updates = vec![("n".into(), "state.n + (1".into()), ("cleared".into(), "".into())];
        let issues = g.issues().join("\n");
        assert!(issues.contains("update “n”: a bracket is not closed"), "{issues}");
        assert!(!issues.contains("update “cleared”"), "an empty value sets None: {issues}");
    }

    #[test]
    fn a_map_router_needs_its_keys_two_branches_and_reducers_on_what_its_workers_write() {
        let (mut g, split, shout) = map_sample();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let fields = g.all_state_fields();
        assert!(fields.contains(&("docs".into(), "list".into())) && fields.contains(&("doc".into(), "str".into())), "{fields:?}");
        // the worker's key without its reducer: one write per item collides
        g.state_fields.retain(|(k, _)| k != "results");
        assert!(has(&g, "“Shout” runs once per item of “docs”, in parallel, and writes “results”: give “results” a reducer"), "{:?}", g.issues());
        g.state_fields.push(("results".into(), "Annotated[list, operator.add]".into()));
        // bad keys, End as a worker
        g.node_mut(split).unwrap().cfg.map_as = "docs".into();
        assert!(has(&g, "the item key must differ from the list key “docs”"));
        g.node_mut(split).unwrap().cfg.map_as = "2x".into();
        assert!(has(&g, "Split: item key “2x” is not a valid Python name"));
        g.node_mut(split).unwrap().cfg.map_as = "doc".into();
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
        assert!(g.connect_also(split, 0, end, 0));
        assert!(has(&g, "each item has to go to a node, not to End"));
        assert!(g.connect(split, 0, shout, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        // conditions do not matter in this mode; switching back to rules brings their checks back
        g.node_mut(split).unwrap().cfg.map_over.clear();
        assert!(has(&g, "has no condition"), "{:?}", g.issues());
    }

    #[test]
    fn making_a_map_router_keeps_the_first_and_the_default_branch() {
        let mut g = Graph::sample();
        let route = g.nodes.iter().find(|n| n.ident == "route_ticket").unwrap().id;
        g.add_rule(route);
        g.node_mut(route).unwrap().rules[1].expr = Some("state.x == 1".into());
        let first = g.targets(route, 0);
        let default = g.targets(route, 2);
        g.make_map_router(route);
        let n = g.node(route).unwrap();
        assert!(n.maps() && n.rules.len() == 2 && n.cfg.map_over == "items" && n.cfg.map_as == "item");
        assert_eq!((g.targets(route, 0), g.targets(route, 1)), (first, default));
        assert!(g.edges.iter().all(|e| e.from != route || e.port < 2));
    }

    #[test]
    fn a_routing_update_node_and_agent_handoffs_are_checked() {
        let (mut g, planner, writer) = command_sample();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert_eq!(g.output_count(g.node(planner).unwrap()), 2);
        // the default branch is last and only last, as for routers
        g.node_mut(planner).unwrap().rules[0].expr = None;
        assert!(has(&g, "Planner: branch “review” has no condition"), "{:?}", g.issues());
        g.node_mut(planner).unwrap().rules[0].expr = Some("state.n >= 3".into());
        // handoffs name working nodes, once, never the agent itself
        for (h, why) in [("nope", "which is not a node of this workflow"), ("writer", "cannot hand off to itself"), ("planner", "")] {
            g.node_mut(writer).unwrap().cfg.handoffs = vec!["editor".into(), h.into()];
            if why.is_empty() {
                assert!(g.issues().is_empty(), "{:?}", g.issues());
            } else {
                assert!(has(&g, why), "{h}: {:?}", g.issues());
            }
        }
        g.node_mut(writer).unwrap().cfg.handoffs = vec!["editor".into(), "editor".into()];
        assert!(has(&g, "hands off to “editor” twice"));
        // without the handoff the editor is unreachable
        g.node_mut(writer).unwrap().cfg.handoffs.clear();
        assert!(has(&g, "Editor has no incoming edge"));
        // switching routing off keeps the default branch's edges
        let worker = g.targets(planner, 1);
        g.set_commands(planner, false);
        assert!(g.node(planner).unwrap().rules.is_empty() && g.targets(planner, 0) == worker);
    }

    /// Start fans out to two Update-state nodes that each set `key`, both lead to End.
    fn fan_out(key: &str) -> (Graph, NodeId, NodeId) {
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, pos2(0.0, 300.0));
        let mut ids = vec![];
        for (name, value) in [("Left", "1"), ("Right", "2")] {
            let id = g.add_node(Kind::UpdateState, pos2(0.0, 100.0));
            let n = g.node_mut(id).unwrap();
            n.name = name.into();
            n.ident = name.to_lowercase();
            n.cfg.updates = vec![(key.into(), value.into())];
            assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
            ids.push(id);
        }
        (g, ids[0], ids[1])
    }

    #[test]
    fn parallel_branches_that_write_one_key_need_a_reducer() {
        let (mut g, _, _) = fan_out("total");
        let issues = g.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].starts_with("“Left” and “Right” run in parallel and both write “total”: give “total” a reducer"), "{issues:?}");
        g.state_fields.push(("total".into(), "Annotated[int, operator.add]".into()));
        assert!(g.issues().is_empty(), "a reducer settles it: {:?}", g.issues());
        g.state_fields[0].1 = "Annotated[int]".into();
        assert!(has(&g, "both write “total”"), "Annotated without a reducer is no reducer");
    }

    #[test]
    fn a_tool_writes_the_keys_every_return_names() {
        let keys = |code: &str| returned_keys(code).join(",");
        assert_eq!(keys("return {\"a\": 1, 'b': 2}"), "a,b");
        assert_eq!(keys("if state:\n    return {\"a\": 1, \"b\": 2}\nreturn {**state, \"a\": 3}"), "a");
        assert_eq!(keys("def helper():\n    return {\"x\": 1}\nasync def more():\n    return None\nreturn {\"a\": helper()}"), "a");
        assert_eq!(keys("if state: return {\"a\": 1}\nreturn {\"a\": 2}"), "a");
        // a return that could be anything, or nothing at all: no key is certain
        for code in ["x = {\"a\": 1}\nreturn x", "return {\"a\": 1}\nreturn build()", "return {}", "pass", "if state:\n    return\nreturn {\"a\": 1}"] {
            assert_eq!(keys(code), "", "{code}");
        }
    }

    #[test]
    fn parallel_tools_that_return_the_same_key_need_a_reducer() {
        let (mut g, left, right) = fan_out("total");
        for id in [left, right] {
            let n = g.node_mut(id).unwrap();
            n.kind = Kind::Tool;
            n.cfg.code = "return {\"total\": 1}".into();
        }
        assert!(has(&g, "“Left” and “Right” run in parallel and both write “total”"), "{:?}", g.issues());
        g.node_mut(right).unwrap().cfg.code = "return compute(state)".into();
        assert!(g.issues().is_empty(), "keys Graphelier cannot tell are not reported: {:?}", g.issues());
    }

    #[test]
    fn agents_side_by_side_trim_the_history_by_removing_single_messages() {
        let (mut g, left, right) = fan_out("total");
        for (id, key) in [(left, "a"), (right, "b")] {
            let n = g.node_mut(id).unwrap();
            n.kind = Kind::Agent;
            n.cfg.output_key = key.into();
            n.cfg.use_history = true;
        }
        assert!(g.writes_history_beside(left) && g.writes_history_beside(right) && g.needs_tolerant_history());
        g.node_mut(left).unwrap().cfg.keep_history = 4;
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let code = crate::export::langgraph_python(&g, "Side by side");
        assert!(code.contains("messages: Annotated[list[AnyMessage], _add_messages]") && code.contains("def _add_messages("), "{code}");
        assert!(code.contains("AIMessage(reply)], 4, beside=True)") && code.contains("AIMessage(reply)], 0, beside=True)"), "{code}");
        // alone, it replaces the list again and `State` is as before
        g.node_mut(right).unwrap().cfg.use_history = false;
        let alone = crate::export::langgraph_python(&g, "Alone");
        assert!(!g.writes_history_beside(left) && !alone.contains("_add_messages") && !alone.contains("beside=True"), "{alone}");
    }

    /// Where removing single messages is not possible, the node never trims and says so.
    #[test]
    fn an_agent_never_trims_beside_a_messages_field_of_its_own_kind() {
        let (mut g, left, right) = fan_out("total");
        for (id, key) in [(left, "a"), (right, "b")] {
            let n = g.node_mut(id).unwrap();
            n.kind = Kind::Agent;
            n.cfg.output_key = key.into();
            n.cfg.use_history = true;
        }
        g.state_fields.push(("messages".into(), "Annotated[list, operator.add]".into()));
        assert!(!g.trims_beside_by_id() && !g.needs_tolerant_history());
        let code = crate::export::langgraph_python(&g, "Side by side");
        assert!(!code.contains("_trim_history") && !code.contains("_add_messages"), "{code}");
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        g.node_mut(left).unwrap().cfg.keep_history = 4;
        assert!(has(&g, "Left: limits the history but writes it beside another node"), "{:?}", g.issues());
    }

    #[test]
    fn only_nodes_that_can_run_in_the_same_step_conflict() {
        // different keys: fine
        let (mut g, _, right) = fan_out("total");
        g.node_mut(right).unwrap().cfg.updates = vec![("other".into(), "2".into())];
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        // one branch is a step longer: Left (step 1) and Later (step 2) never run together
        let (mut g, _, right) = fan_out("total");
        g.node_mut(right).unwrap().cfg.updates = vec![];
        let later = g.add_node(Kind::UpdateState, pos2(0.0, 200.0));
        g.node_mut(later).unwrap().cfg.updates = vec![("total".into(), "3".into())];
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
        g.edges.retain(|e| !(e.from == right && e.to == end));
        assert!(g.connect(right, 0, later, 0) && g.connect(later, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        // a router's destinations are alternatives: only one runs
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let route = g.add_node(Kind::Conditional, pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, pos2(0.0, 300.0));
        g.node_mut(route).unwrap().rules[0].expr = Some("state.input == \"a\"".into());
        assert!(g.connect(start, 0, route, 0));
        for port in 0..2 {
            let id = g.add_node(Kind::UpdateState, pos2(0.0, 200.0));
            g.node_mut(id).unwrap().cfg.updates = vec![("total".into(), "1".into())];
            assert!(g.connect(route, port, id, 0) && g.connect(id, 0, end, 0));
        }
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        // after a join both branches are one again: the join target and a node after it do not conflict
        let (mut g, left, right) = fan_out("a");
        g.node_mut(right).unwrap().cfg.updates = vec![("b".into(), "2".into())];
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
        let merge = g.add_node(Kind::UpdateState, pos2(0.0, 200.0));
        g.node_mut(merge).unwrap().cfg.updates = vec![("total".into(), "3".into())];
        g.edges.retain(|e| e.to != end);
        for from in [left, right] {
            g.edges.push(Edge { from, port: 0, to: merge, to_port: 0, kind: EdgeKind::Join });
        }
        assert!(g.connect(merge, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
    }

    #[test]
    fn a_reducer_field_starts_from_its_value_type() {
        assert_eq!(base_type("Annotated[int, operator.add]"), "int");
        assert_eq!(base_type("Annotated[list[dict[str, int]], operator.add]"), "list[dict[str, int]]");
        assert_eq!(base_type(" str "), "str");
        assert!(has_reducer("Annotated[dict, operator.or_]") && has_reducer(MESSAGES_TYPE));
        assert!(!has_reducer("list") && !has_reducer("Annotated[int]"));
        let g = Graph {
            state_fields: vec![("n".into(), "Annotated[int, operator.add]".into()), ("d".into(), "Annotated[dict, operator.or_]".into())],
            ..Default::default()
        };
        let v = crate::json::parse(&g.default_input_json()).unwrap();
        assert_eq!(v.get("n").and_then(crate::json::Value::num), Some(0.0), "not \"\": 0 + 1 works");
        assert!(matches!(v.get("d"), Some(crate::json::Value::Obj(_))));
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
    fn missing_env_reports_keys_for_the_providers_in_use() {
        let mut g = Graph::default();
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        g.node_mut(a).unwrap().cfg.model = "openai:gpt-4o".into();
        let none = |_: &str| -> Vec<EnvVar> { vec![] };
        // Only meaningful when the test machine has no such key; clear the lookup by naming a fresh variable.
        g.node_mut(a).unwrap().cfg.model = "$GRAPHLR_TEST_MODEL_UNSET".into();
        assert_eq!(g.missing_env(&none("")), vec!["GRAPHLR_TEST_MODEL_UNSET (the model name; no fallback is set)".to_string()]);
        let set = vec![EnvVar::new("GRAPHLR_TEST_MODEL_UNSET", "no-provider-model", false)];
        assert!(g.missing_env(&set).is_empty());
        let set = vec![EnvVar::new("GRAPHLR_TEST_MODEL_UNSET", "groq:llama", false)];
        let missing = g.missing_env(&set);
        assert!(missing.is_empty() || missing == vec!["GROQ_API_KEY".to_string()], "{missing:?}");
        assert_eq!(g.model_vars(), vec!["LLM_MODEL".to_string(), "GRAPHLR_TEST_MODEL_UNSET".to_string()]);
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
    fn context_candidates_list_what_other_steps_write_first() {
        let mut g = Graph::default();
        let a = g.add_node(Kind::Agent, pos2(0.0, 0.0));
        let b = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        {
            let n = g.node_mut(a).unwrap();
            n.name = "Preflight".into();
            n.cfg.output_key = "preflight_report".into();
            n.cfg.prompt = "Request: {state.request}".into();
        }
        {
            let n = g.node_mut(b).unwrap();
            n.cfg.output_key = "dev_summary".into();
            n.cfg.context_keys = vec!["preflight_report".into()];
        }
        let keys: Vec<(String, Vec<String>)> = g.context_candidates(b);
        assert_eq!(keys[0], ("preflight_report".to_string(), vec!["Preflight".to_string()]));
        assert_eq!(keys[1].0, "dev_summary", "its own answer from the last round is offered");
        let inputs: Vec<&str> = keys.iter().skip(2).map(|(k, w)| {
            assert!(w.is_empty());
            k.as_str()
        }).collect();
        assert!(inputs.contains(&"request"), "run inputs come last: {keys:?}");
        assert!(!keys.iter().any(|(k, _)| k == "messages"));
        let fields: Vec<String> = g.all_state_fields().into_iter().map(|(k, _)| k).collect();
        assert!(fields.contains(&"preflight_report".to_string()));
    }

    #[test]
    fn port_offsets_are_centred() {
        assert_eq!(port_offsets(1, 220.0), vec![0.0]);
        assert_eq!(port_offsets(2, 220.0), vec![-32.0, 32.0]);
        assert_eq!(port_offsets(3, 220.0), vec![-80.0, 0.0, 80.0]);
        assert_eq!(port_offsets(3, 70.0), vec![-24.0, 0.0, 24.0], "too close together on the whole grid");
        // on the grid or the half grid, apart and inside the card, down to the one case that has no room
        for width in [220.0, 218.0, 74.0, 70.0] {
            for n in 1..=8 {
                let o = port_offsets(n, width);
                assert!(o.windows(2).all(|w| w[1] > w[0]) && o.iter().all(|x| x.abs() < width / 2.0 - 8.0), "{n} on {width}: {o:?}");
                assert!((n == 8 && width < 100.0) || o.iter().all(|&x| x == snapped(x, HALF_GRID)), "{n} on {width}: {o:?}");
            }
        }
        // many branches tighten so they stay inside the card
        let o = port_offsets(8, 220.0);
        assert!(o.iter().all(|x| x.abs() <= 110.0 - 14.0 + 0.01));
    }

    #[test]
    fn expanding_an_agent_draws_the_same_loop_and_refuses_what_it_would_lose() {
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let agent = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, pos2(0.0, 200.0));
        assert!(g.connect(start, 0, agent, 0) && g.connect(agent, 0, end, 0));
        assert_eq!(g.expand_agent(agent).unwrap_err(), "Can't expand AI agent 1: it has no tools, so there is no loop to draw");
        g.tools.push(ToolDef { name: "lookup".into(), description: "Look up".into(), params: "word: str".into(), returns: "str".into(), code: "return word".into(), ..Default::default() });
        {
            let c = &mut g.node_mut(agent).unwrap().cfg;
            c.tools = vec!["lookup".into()];
            c.approve_tools = vec!["lookup".into()];
            c.max_tool_calls = 3;
            c.resume = true;
        }
        let name = g.node(agent).unwrap().name.clone();
        assert!(g.expand_agent(agent).unwrap_err().ends_with("it continues its own conversation"));
        g.node_mut(agent).unwrap().cfg.resume = false;
        g.expand_agent(agent).unwrap();
        assert_eq!(g.node(agent).unwrap().kind, Kind::Model, "the node keeps its id");
        let tools = g.nodes.iter().find(|n| n.kind == Kind::ToolNode).unwrap();
        assert_eq!((tools.name.clone(), tools.cfg.tools.clone(), tools.cfg.approve_tools.clone(), tools.cfg.max_tool_calls), (format!("{name} tools"), vec!["lookup".to_string()], vec!["lookup".to_string()], 3));
        let tools = tools.id;
        let gate = g.nodes.iter().find(|n| n.kind == Kind::Conditional).unwrap().id;
        assert_eq!((g.targets(agent, 0), g.targets(gate, 0), g.targets(gate, 1), g.targets(tools, 0)), (vec![gate], vec![tools], vec![end], vec![agent]));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(crate::export::needs_checkpointer(&g), "the Tool node asks first");
    }

    #[test]
    fn expanding_an_agent_that_leads_to_a_router_puts_a_merge_between_the_two() {
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, pos2(0.0, 0.0));
        let agent = g.add_node(Kind::Agent, pos2(0.0, 100.0));
        let route = g.add_node(Kind::Conditional, pos2(0.0, 200.0));
        let end = g.add_node(Kind::End, pos2(0.0, 300.0));
        g.tools.push(ToolDef { name: "lookup".into(), description: "Look up".into(), params: "word: str".into(), returns: "str".into(), code: "return word".into(), ..Default::default() });
        g.node_mut(agent).unwrap().cfg.tools = vec!["lookup".into()];
        for (from, port, to) in [(start, 0, agent), (agent, 0, route), (route, 0, end), (route, 1, end)] {
            assert!(g.connect(from, port, to, 0));
        }
        g.expand_agent(agent).unwrap();
        let gate = g.targets(agent, 0)[0];
        let merge = g.targets(gate, 1)[0];
        assert_eq!((g.node(merge).unwrap().kind, g.targets(merge, 0)), (Kind::Merge, vec![route]));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let y = |id| g.node(id).unwrap().pos.y;
        assert!(y(gate) < y(merge) && y(merge) < y(route), "there is room for the new cards");
    }
}
