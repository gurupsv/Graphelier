# Core model and authoring

Read before changing `model.rs`, `nodegen.rs`, node settings or routing. Paths are relative to the repository root.
Start at [AGENTS.md](../../AGENTS.md).

## Core data model (`src/model.rs`)

* `Graph { nodes, edges, state_fields, tools, settings, env, mcp_servers, base_dir, provenance }`. Node ids are `u32`
  allocated by the graph (`add_node`, `push_node`); never reuse or renumber them: `Provenance` maps
  ids to source text.
* `Kind`: `Start, Conditional, Merge, End, Agent, Tool, UpdateState, Human, Subgraph`. `Kind::label()` is the
  human label (e.g. `"AI agent"`); the exporter writes it into stub docstrings
  (`"""Priority agent (AI agent)"""`) and the importer reads it back (`parse_marker`), so **changing a
  label breaks round-tripping of previously exported files**.
* **A `Conditional` node is a router function sitting between its source node and the destinations**,
  not an edge attribute. Each `Rule` is one output port (`Edge.port` = rule index). A rule whose
  `expr` is `None` is the default branch and is always last (`add_rule` inserts before it).
  Rule expressions are written `state.key == "x"`; export rewrites `state.key` to `state["key"]`.
  A router is not a LangGraph node, so a branch (of a Conditional or of a node with `commands()`) that leads straight to
  a Conditional cannot run: `router_target_issues` (runtime: `router_target_problems`, same text) reports it, for
  imported nodes too.
* `Edge { from, port, to, to_port, kind }` with `EdgeKind`:
  * `Static`: normal `add_edge` / conditional branch.
  * `Join`: one of several sources in `add_edge([a, b], c)`; the target is typically a `Merge` node.
  * `Dynamic`: decided at run time (`Command(goto=..)`, `Send`, `destinations=`). Drawn dashed,
    **never exported** and not validated.
* `Graph::issues()` is the validation shown in the status bar (missing Start/End, unconnected outputs, ...), the messages
  of `located_issues()`, which also says where each one is (`Place`). For nodes
  built in Graphelier, `node_key_and_rule_issues` also requires that declared state fields and the keys nodes write (output /
  context / answer / update keys) are Python names, that a rule-based router's branch without a condition is the last
  one and the last one has none (the generator returns the last branch unconditionally, so a condition there was
  silently ignored), and that conditions and update values pass `model::expr_problem` (empty, brackets, unterminated
  string, `=` instead of `==`, several statements; not a full parser). A declared state type runs as Python when the
  graph is built, so both accept only plain types (`model::type_allowed` = `graphelier_run.type_allowed`: names, `[..]`, `|`,
  constants, no calls), report the same text, and export writes `object` for the rest. `problems_of`
  (`node_key_and_rule_problems`) also compiles every expression; **keep the two in step**. LLM routers are exempt from
  the branch rules (their branches are descriptions). `parallel_write_issues` (runtime: `parallel_write_problems`,
  identical text) walks every fan-out (one output port with several targets) step by step, as LangGraph's supersteps
  run: two nodes on different branches that write one key (`Graph::node_writes`; a Tool node writes the keys every `return {..}` of its code names, `model::returned_keys` = `graphelier_run.returned_keys`) in
  the same step without a reducer (`model::has_reducer`: `Annotated[type, reducer]`) are reported. Router destinations
  are alternatives, a join target merges branches. A reducer field's initial value comes from `model::base_type` (same
  in `graphelier_run.default_input`). `Graph::connect` replaces an existing edge on the same output port only for Conditional
  sources (other nodes may fan out); **`Graph::connect_also`** (Shift-drop on the canvas) adds a destination to a branch
  instead, and `Graph::targets(from, port)` lists them in edge order. A branch with several destinations is exported as
  `add_conditional_edges(src, lambda state: {"b": ["b:x", "b:y"], ...}[router(state)], {"b:x": "x", ...})`
  (`export::branch_keys` / `fan_out_lambda`; `graphelier_run.branch_keys` is the same rule): the router function stays
  unchanged, a single-destination branch keeps its name as key (so routers without a fan-out export byte-identically as
  before), and the importer reads the lambda back (`fan_out_path`, fixture `branch_fan_out.py`). Their writes are
  checked by `parallel_write_issues`.
* **Map routers** (`Node::maps`: a rule router with `cfg.map_over` set; `cfg.map_as` is the item key): branch 0's nodes
  run once per
  item of the list, in parallel, each with `{**state, map_as: item}` (LangGraph `Send`); branch 1 (the default) is taken
  for an
  empty list. Generated as `return _send_each(state, "list", "item", ["worker", ...]) or "<default>"`
  (`nodegen::map_router_def`,
  `router_def_in`; helper `SEND_EACH_HELPER`, the same text in `graphelier_run.py`, a `runtime` test compares them); the
  path_map only
  draws the edges (never the fan-out lambda). `map_issues` (runtime `map_problems`, same texts): keys are Python names
  and differ,
  exactly two branches, the empty-list branch has one destination, no End among the workers, and **every key a worker
  writes has
  a reducer** (one write per item). Rule conditions are kept but ignored in this mode. `Graph::make_map_router` (the
  inspector's
  third mode) keeps the first and the default branch. The importer reads the generated body back (`Cx::map_router`,
  fixture
  `map_reduce.py`). Test: `runner::tests::a_map_router_runs_its_worker_once_per_item_in_parallel`.
* **Command routing** (`Node::commands`: an Update-state node with `rules`): one output port per rule (`output_count`),
  the
  last rule the default; it returns `Command(update=update, goto=..)` per branch (conditions see the state before its
  update) with `-> Command[Literal[..]]` (`nodegen::node_def_in`; the runtime's `update_unit(n, gotos)` +
  `destinations=`).
  Its edges are never written as `add_edge` and cannot be join sources. `Graph::set_commands` switches it (inspector:
  *Pick the next node here*); `branch_rule_issues` checks its rules like a rule router's.
* **Code routes** (`Node::code_routes`: a Tool node with `goto_code`): the code returns `Command(goto=..)`, possibly
  with `Send`s; the node's edges become `-> Command[Literal[..]]` (runtime: `destinations=`), never `add_edge`, and may
  not lead into a router or a join.
* **Map worker input** (`NodeCfg::map_payload`): a dict expression over `item` and `state.x`, passed to `_send_each` as
  a lambda; the importer reads that form back.
* **Subgraph steps**: `_subgraph_call` passes the child's node names as `graphelier_steps` metadata; the tracer emits
  `step_start` / `step_end` / `step_error` under the parent node (`RunState::apply_event`).
* **Subgraphs** (`Kind::Subgraph`, `NodeCfg::subgraph` = a project folder or a single `.graphelier.json` relative to
  `Graph::base_dir` (`model::subgraph_manifest`, `nodegen::read_subgraph`),
  `subgraph_inputs` (its key, ours) /
  `subgraph_outputs` (ours, its key); none = the keys both workflows have, `nodegen::subgraph_keys` =
  `graphelier_run.subgraph_keys`):
  * `base_dir` is not saved. `projectdir::read_dir`, `App::open_project` (single file: its folder), `write_folder` and
    merge Apply set it.
    The in-app run writes absolute subgraph paths into its temp copy (`Graph::clone_for_run` in
    `runview::write_definition`).
  * Generated: `_<IDENT>_MODULE = "<the child's generated module>"`, `_<ident>_graph()` =
    `_embedded_module(..).graph.compile()` (no checkpointer: it uses the run's; `cache=module._node_cache()` when it has
    cached nodes, as LangGraph passes no cache down), and the node returns
    `_subgraph_call(graph, state, ins, outs, json.loads(<child initial input>))`. `SUBGRAPH_HELPER` has the same text in
    `graphelier_run.py`. `nodegen::subgraph_of` reads the child (cached by a fingerprint of its files, as the code preview
    asks
    every frame) and detects cycles with a thread-local stack.
  * A missing folder or a cycle becomes a `raise` in the generated function, with the same text as the runtime's
    `DefinitionError` (`build_app(.., nested=..)`, which compiles a nested definition without a checkpointer or
    breakpoints). `issues()` does no IO: it reports only an empty path and bad keys.
  * `runtime::requirements` starts from `tools/requirements.txt` and reads the children (`runtime::subgraphs`, nested ones too, each once) for model providers,
    MCP and the tool package; one it cannot read becomes a comment line.
    Test: `runtime::tests::requirements_include_what_subgraphs_need`.
  * The importer marks `add_node("x", name)` as a subgraph when `name = something.compile()`, and also
    `add_node("x", b.compile())` (fixture `subgraph_compiled.py`); its code stays in the source.
  * Test: `runner::tests::a_subgraph_node_runs_another_project_and_a_cycle_is_refused`.
* **Reliability** (`NodeCfg::retry*`, `cache` / `cache_ttl`, `defer`, `on_error` / `error_key`; any node that does
  work):
  * Generated by `export::reliability_args` (`add_node(.., retry_policy=RetryPolicy(..), cache_policy=CachePolicy(..),
    defer=True,
    error_handler=_on_error(key, target))`). The runtime's `reliability_options` passes the same options.
  * Retry details are written only with `retry > 0`; `retry_on` names go through `_exceptions([..])`.
  * `_exceptions` / `_on_error` are `nodegen::RELIABILITY_HELPER`, with the same text in `graphelier_run.py`.
  * The cache key is `key_func=_cache_key()` (`nodegen::CACHE_KEY_HELPER`, same text in `graphelier_run.py`): the input and the
    whole workflow, which is the module's own file, or `_workflow_bytes(d)` in the runtime (with its subgraph projects, without
    secret values). Not the node alone: a cached result holds the node's writes, and they name the next node, so a result from
    before a change of the wiring would end the run early. Test:
    `runner::tests::workflows_that_share_a_cache_keep_their_own_results`.
  * Any caching node makes the graph compile with `cache=_node_cache()` (`nodegen::CACHE_HELPER`, same text in
    `graphelier_run.py`; `CACHE_URL` = memory, SQLite or Redis; the in-app runner removes it; `runner::tests::a_redis_cache_serves_a_later_process_and_a_missing_server_does_not_stop_a_run`). A patched imported module gets
    `cache=` added to its `compile()` (`export::compile_calls`), or the export falls back to appending when there is
    none.
  * The error handler replaces the node's edges on failure: only the target runs, and End is allowed. It counts as a way
    into its target (`issues()` "no incoming edge"), and its key (`model::error_key_of`, default `error`) is a state
    field.
  * Checks: `reliability_issues` / `reliability_problems`, with the same texts.
  * Unset = LangGraph's defaults: these are graph structure, not environment knobs.
  * Test: `runner::tests::a_failing_node_is_retried_then_handled_and_a_cached_node_runs_once`.
  * **Async code and timeouts (4.3c)**: `NodeCfg::code_async` (Tool nodes) and `timeout` (seconds; not Human).
    * **Decision: graphs stay synchronous.** LangGraph runs async nodes and enforces `timeout=` / `TimeoutPolicy` only
      under `ainvoke` / `astream`; a plain `invoke` fails on an async node, and a sync node with a timeout is refused.
    * Such a node is added as `_bounded(fn[, seconds])` (`export::add_node_args`, runtime `build_app`).
      `nodegen::BOUNDED_HELPER` has the same text in `graphelier_run.py`.
    * An `async def` runs through `asyncio.run(asyncio.wait_for(..))`, so it is really cancelled.
    * Sync code runs in a **daemon** thread with a copied context: `join(seconds)`, then `TimeoutError`, and the call is
      abandoned. A thread-pool worker would be joined at interpreter exit and hold a CI run until the slow call ended.
    * Checks: "a timeout does not apply to a human input node", "only a Python step can have async code".
    * Test: `runner::tests::async_python_steps_run_and_slow_nodes_time_out`, which also checks the process exits
      promptly.
* **Workflow version** (`Settings::version`, saved as `settings.version` only when set): the author's own label, shown by
  `chrome.rs` (`version_label`). It changes nothing in the code or a run, and is not the format `version` at the top of
  the file, which says how to read it.
* **Shared instructions** (`Settings::shared_prompt_file` / `shared_prompt`, `NodeCfg::shared_prompt`, default on;
  design: `docs/SHARED_PROMPT_DESIGN.md`): agents, asked agents and Model nodes wrap their system prompt in
  `_with_shared` / `_system_messages` (`nodegen::SHARED_PROMPT_HELPER`, the same text in `graphelier_run.py`): the node's own, then the file
  (else `LLM_SHARED_PROMPT_FILE`), then the typed text. The helper is in generated code even with nothing set, so
  the variable works there too. `App::run_env` sets `GRAPHLR_PROJECT_DIR` when `Graph::reads_shared_file`. Test:
  `runner::tests::shared_instructions_end_the_system_prompts_in_the_module_and_the_runtime`.
* **Sub-agents** (`NodeCfg::subagents` on the caller, `ask_description` on the asked agent;
  `docs/AGENT_AS_TOOL_DESIGN.md`):
  one `ask_<ident>(task)` tool each, running that agent with its own settings and an empty conversation; it returns the
  text (answer fields as JSON) and writes nothing to state. An asked agent with no edges, handoff or "on failure" into
  it
  is a **helper** (`Graph::is_helper` = `graphelier_run.is_helper`): no `add_node`, no output key needed, no state writes.
  Generated code reuses the `_<ident>_agent()` factory; the caller runs inside `_tools_see(state)`. Checks
  (`subagent_issues` / `subagent_problems`, same texts): no cycles; an asked agent has a description and no handoffs or
  "ask first" tools. `Graph::set_ident` keeps callers pointing at a renamed node. **Run log:** the `ask_*` tool carries
  `metadata = {"graphelier_agent": ident}` (generated code and runtime), so the tracer adds `agent` and `via` (the ask call's
  id) to the `llm_*` / `tool_*` events below it; `CallInfo` keeps them, `runturn::nest` groups those lines and `runlog`
  draws them under the call (in an opened turn; flat below the group while the call still runs). Turns, their tokens and
  `llm_token` are the node's own: sub-agents do not stream, their cold prompt cache is not counted against the node, and
  repeated-call detection is per ask call. Node and run totals include them. Test:
  `runner::tests::agents_ask_other_agents_as_tools_in_the_module_and_the_runtime`.
* **Agent handoffs** (`NodeCfg::handoffs`, idents): one `_handoff(node, output_key)` tool each
  (`nodegen::HANDOFF_HELPER`, the
  same text in `graphelier_run.py`), returning `Command(goto=node, graph=Command.PARENT, update={output_key: task})`; this
  works
  although the agent's graph is invoked inside the node function (LangGraph re-targets the parent command to the outer
  graph). The agent's `add_node` gets `destinations=(..)` (LangGraph's drawing then omits the node's static edges, which
  still run; `check_langgraph.py` adds the builder's static edges for that reason). A handoff counts as a way into its
  target (`issues()` "no incoming edge"). `handoff_issues` / `handoff_problems`: existing working nodes, not itself,
  once.
  The tracer reports the `ParentCommand` that ends the agent as `node_end`, not `node_error`. The mock model calls the
  first
  `transfer_to_*` tool the prompt names. Tests:
  `runner::tests::command_routing_and_an_agent_handoff_run_in_the_module_and_the_runtime`,
  fixture `command_authoring.py`.
* `port_offsets(n, width)`: port positions from the middle of the card; spacing is about 72 px, tightened for many
  ports and rounded to the grid, or to the half grid when that is too tight (see `ui.md`, Grid).

## Authoring model (graphs built in Graphelier)

* **Environment (`src/env.rs`, `src/config.rs`)**: `Graph.env` (per workflow, in the project file) and `App.config`
  (`settings.json` in
  `config::config_dir()`, override with `GRAPHLR_CONFIG_DIR`; its Default profile holds the shared list of variables). The
  layers of a local run, lowest to highest: the shell Graphelier was started from, the **profile the tab runs with**
  (`App::profile_vars`; a profile gives exactly what its cells say: another profile is *not* layered over Default), the
  workflow's own values (they win; an empty one means "not set here"). A profile's empty value is passed (it beats the
  shell on purpose).
  `App::effective_env` (profile values, then the workflow's non-empty ones) is what `Handle::spawn` puts into the Python
  process environment; `missing_env`, `tracing_for` and the Options count take `profile_vars()` too. **Secret values
  must never reach project files,
  exported Python, logs or toasts**: `env::to_json(.., false)` drops them, the run log prints names only.
* **Design rule: configuration comes from the environment, never from hardcoded defaults.** A variable that needs
  a value (provider keys and base URLs, `LLM_MODEL`, tracing and tuning knobs such as `LANGFUSE_FLUSH_INTERVAL`
  / `LANGFUSE_FLUSH_AT`, `LANGFUSE_BASE_URL`, ...) is set by the user in the workflow's Environment table (State &
  tools), or in the global one, and is the only place it is "hardcoded". `tools/graphelier_runner.py`, `runview.rs`
  and generated code only read it (`os.environ`) and must not `setdefault` / inject a value for it. If a
  tunable needs a value to work well, document the variable and the recommended value (README, UI hint,
  or the run log's status line) instead of baking it in. The only variables Graphelier itself sets are its own
  `GRAPHLR_*` plumbing (`GRAPHLR_PROJECT_DIR`, `GRAPHLR_OPENAI_RESPONSES`, ...), which are not user configuration.
  **Every new knob follows this pattern (framework design language; check it in review):**
  1. *Each tunable of the framework has an environment variable.* Model-call and agent behaviour use `LLM_*`
     (`LLM_TIMEOUT`, `LLM_MAX_RETRIES`, `LLM_REASONING_EFFORT`,
     `LLM_KEEP_TOOL_RESULTS`, `LLM_CLEAR_AFTER`); tool templates use `GRAPHLR_<TOOL>_*` (`GRAPHLR_SHELL_*`,
     `GRAPHLR_READ_FILE_*`, `GRAPHLR_GREP_*`, `GRAPHLR_GIT_DIFF_*`,
     `GRAPHLR_LIST_DIR_*`, `GRAPHLR_CODEGRAPH_*`, `GRAPHLR_FETCH_URL_CHARS`, `GRAPHLR_MCP_TIMEOUT`). A number written into the runtime, the generator or a template
     that changes what a run does is a bug.
  2. *Precedence: the node's own setting, then the variable, then nothing.* A per-node field (`NodeCfg`) uses an "unset"
     value (0 / empty) that means "from the
     environment"; a value set on the node wins. Unset everywhere = the feature is off or the provider / library keeps
     its own default: never a Graphelier default.
  3. *Two exceptions.* Output budgets of tool templates: a tool cannot return unbounded text, so its limits have a
     fallback in the template, read through
     `env_limit("GRAPHLR_…", fallback)` (`tooltpl/prelude.py`; a bad value falls back) and listed in the template's header
     comment / README. And the MCP time limit, `GRAPHLR_MCP_TIMEOUT`, 60 seconds when unset (`nodegen::MCP_HELPER`,
     `mcplist.rs`): an MCP server is a program of someone else's, and one that never answers would hold the run or the
     window for good; a bad value is refused, not replaced. Nothing else gets a fallback.
  4. *Same rule in both places:* the generated helper (`nodegen.rs`) and `tools/graphelier_run.py` read the same variables
     with the same precedence and the same
     `ValueError` text for a bad value; add a `runner::tests` test that checks both (pattern:
     `clearing_settings_come_from_the_environment_unless_the_node_sets_them`).
  5. *Make it discoverable:* an `env::PRESETS` entry (Add variable), a hint in the inspector naming the variable ("0 =
     LLM_…"), the schema `description`, a row in `docs/reference/environment.md`.
* Model fields (`cfg.model`, `cfg.router_model`) are `provider:model`, `$VAR`, `$VAR|fallback`, or empty = use
  `Settings.default_model` (default `$LLM_MODEL|anthropic:claude-sonnet-5-5`). Always go through
  `Graph::model_of` / `Graph::resolved(node)` before generating code; nodegen turns `$VAR` into
  `os.environ[..]` / `os.environ.get(..)`. Mock runs fill unset model variables with a placeholder.

* `Node.cfg: NodeCfg` is one flat struct for every kind (agent model/prompts/tools/output key, tool code,
  updates, LLM-router settings, human question/answer key, retry, breakpoints, notes). Defaults per kind:
  `NodeCfg::for_kind`. `Graph.tools: Vec<ToolDef>`, `Graph.settings` (checkpointer, recursion limit,
  description). `Kind::Human` is the `interrupt()` node; its label is part of the docstring marker, same
  rule as above.
* `Settings.max_concurrency` (0 = unset, then `GRAPHLR_MAX_CONCURRENCY`, then none) is LangGraph's `max_concurrency`.
  In a sync run it is the size of a thread pool, so anything that waits on a worker for other work of the same pool
  deadlocks: `custom` / `messages` streaming holds one worker (`graphelier_run._stream_modes` drops them at a limit
  of 1), and a Functional API entrypoint waits for its tasks (`graphelier_runner.run_limit` passes no limit). The
  generated `_max_concurrency` helper is the same text in `nodegen.rs` and `graphelier_run.py`.
* Idents of nodes made in Graphelier are editable and follow the display name (`slug_ident`) until the user
  edits them; idents of imported nodes (`Graph::is_imported`) are read-only and their cfg is ignored by
  export (their code stays in the source).
* `Graph::all_state_fields()` = declared fields + every key nodes read/write; it feeds the generated
  `State` class and the run input. `default_input_json()` builds the initial run state.
* Placeholders in prompts are `{state.key}` and are filled at run time by the generated `_fmt` helper.
  Rule expressions keep the `state.key` -> `state["key"]` rewrite.
* `NodeCfg.resume` (agents, "Continue its own conversation when a loop comes back"): the agent keeps its own
  conversation (prompts, tool calls, results, answers; system messages left out) in the state key
  `model::conversation_key(ident)` = `<ident>_conversation` (type `list`, added by `all_state_fields`) and a later visit
  sends it before the new prompt, so a looped agent does not re-read what it already read and the provider's cache
  matches the earlier part. Generated code and `graphelier_run.agent_node` do the same; test
  `runner::tests::an_agent_that_resumes_gets_its_own_earlier_conversation_on_the_next_visit`. Pair it with
  `keep_tool_results` (the conversation grows each round) and drop the agent's own output key from its `context_keys`
  (it is already in the conversation).
* **Deterministic status routing**: a rule or update expression may call `status(text)`; `nodegen::py_expr` /
  `graphelier_run.py_expr` rewrite it to `_status(..)` (`nodegen::STATUS_HELPER`, the same text in `graphelier_run.py`, a
  `runtime` test compares them), which returns the value of the first `STATUS: x` / `VERDICT: x` line in lower case (""
  when none; markdown around the label ignored). `status(state.test_report) == "pass"` is an exact match
  (`pass_needs_seam` is not `pass`) and costs no model call: prefer it over an LLM router when the agent writes a status
  line. Test: `runner::tests::status_rules_route_on_the_reports_status_line`.
* **LLM routers** ask through `_ask_route(llm, prompt, routes, router, instruction="", structured=False, several=False,
  send=None)`; `router_multi` returns a list, `router_send` (a state key) turns the answer into `Send`s
  (`nodegen::ASK_ROUTE_HELPER`, same text in `graphelier_run.py`, a `runtime` test compares them): the prompt, the routes
  with descriptions, then `NodeCfg::router_instruction` (`{routes}` = the names; empty = "Answer with exactly one of:
  {routes}", the old prompt). `router_structured` uses `with_structured_output` with a `choose_route` schema (`route`
  enum + `reason`); the mock model answers that tool with the first route. Test:
  `runner::tests::an_llm_router_answers_through_a_tool_after_its_own_instruction`. Text replies are read with
  `_route(reply, routes, router)` (`nodegen::ROUTE_HELPER`, the same text in `graphelier_run.py`, a `runtime` test compares
  them): the whole reply or its first line equal to a route name (markdown / quotes stripped), else exactly one name as
  a whole word (`pass` is not in `pass_needs_seam`); no match or several -> the last route **plus a line on stderr
  naming the reply** (never silent). Temperature: the node's `temperature`, else `LLM_ROUTER_TEMPERATURE`
  (`_env_temperature`, `nodegen::ENV_TEMPERATURE_HELPER`, `nodegen::router_model_call`), else none; no fixed 0. Test:
  `runner::tests::an_llm_router_reads_the_reply_strictly_and_takes_its_temperature_from_the_node_or_environment`
  (generated module and runtime, end to end).
* `NodeCfg.context_keys` (agents): state keys whose values are appended to the user message as `## <Key in words>`
  sections by the generated `_sections` helper (empty values left out; a key the
  prompt already inserts as `{state.key}` is skipped; the agent's own answer key is labelled "Your previous ..."). This
  is how a later agent gets an earlier one's output (preflight -> developer / tester / reviewer).
  The inspector lists `Graph::context_candidates` (keys written by other nodes first, then run inputs) as checkboxes.
  Tests: `nodegen::tests::agents_take_earlier_outputs_as_labelled_sections`,
  `runner::tests::context_keys_reach_the_model_and_empty_ones_do_not`.
* **Model request options** (timeout, retries, reasoning effort, sampling): every `init_chat_model(..)` the generator
  writes (`nodegen::model_call`: agents, their fallback models and LLM routers) ends in `**_llm_options()`, a helper
  added only when missing (`nodegen::LLM_OPTIONS_HELPER`, the same text in `graphelier_run.py`).
  * Variables: `LLM_TIMEOUT` (seconds, `timeout=`), `LLM_MAX_RETRIES`, `LLM_REASONING_EFFORT`, `LLM_MAX_TOKENS`,
    `LLM_TOP_P`, `LLM_SEED`. Unset adds nothing (provider defaults); a bad value raises a `ValueError` naming the
    variable. Providers whose chat class has no such field reject it, which is why they are opt-in.
  * Per node, and winning over the variable: `NodeCfg::reasoning` (one of `model::REASONING_LEVELS`, empty =
    environment), `llm_timeout` / `max_tokens` (0 = environment), `llm_max_retries` / `top_p` / `seed` (`None` =
    environment). Passed as `**_llm_options("low", max_tokens=800)` (`nodegen::own_options` / `node_model_call` /
    `router_node_model_call`; runtime `own_options(c)` -> `new_chat_model(.., own)`).
  * An unknown reasoning level, or `top_p` outside 0..1, is an `issues()` / `problems_of` entry (same text).
  * Tests: `runner::tests::model_timeout_and_retries_come_from_the_environment`,
    `runner::tests::reasoning_effort_comes_from_the_environment_unless_the_node_sets_it`,
    `runtime::the_runtime_reads_report_status_lines_like_generated_code` (parity).
* **Structured answers** (`NodeCfg::answer_fields`: `(name, type, description)`, types `model::ANSWER_TYPES`): the agent
  gets
  `response_format=_answer_format("<ident>_answer", [..])` (`nodegen::ANSWER_FORMAT_HELPER`, the same text in
  `graphelier_run.py`):
  a `ToolStrategy` over a JSON schema, so any tool-calling model can answer; the node returns
  `result["structured_response"]`
  (a dict) under its output key, whose state type is then `dict` (`all_state_fields`, runtime `fields`). The tuple stays
  flat: a name `a.b` nests under the earlier `object` / `list[object]` field `a`, a type `enum:x|y` limits the value and
  a trailing `?` leaves the field out of `required`. Answer-field
  checks have
  the same texts in `issues()` and `problems_of`
  (`runtime::tests::agent_setting_mistakes_read_the_same_in_the_app_and_the_runtime`).
  The mock model answers through the bound `*_answer` tool with a placeholder per field.
* **Agent middleware order** is fixed: `_summarization(..) + _model_fallback(..) + _stream_retry() +
  _context_edits(..) + _call_limits(..)`, then `+ _tool_approval(..)` for an agent with "ask first" tools. All but the approval are written for
  every generated agent; those with a setting return `[]` when it is off.
* **Mid-answer retry** (`_stream_retry()` in an agent, `_retried(model, call)` elsewhere; `nodegen::STREAM_RETRY_HELPER`, same text in `graphelier_run.py`): the client
  library only retries before the answer starts, so an error sent in the stream (`APIError`, status 200, and
  langchain-openai's `OpenAIStreamServerError` / `OpenAIResponsesServerError`) or a dropped connection (any subclass of
  `APIConnectionError` except a timeout) is retried here, the call alone, with the conversation kept. The count is the model's `max_retries` (node,
  else `LLM_MAX_RETRIES`, else the client's own); waits of 5, 20, then 60 s.
  `_retried` is in `_model_step`, `_ask_route`, around each model of `_with_model_fallbacks` (so the same model is tried
  again before the next one) and inside `_bind_tools` for a forced choice. The last two return a runnable without
  `max_retries`, which `_retried` leaves alone, so a call is never retried twice over. The summarising call has no retry of
  Graphelier's: LangChain's middleware makes up to three attempts at any error, whatever `LLM_MAX_RETRIES` says. A new place
  that calls a model needs `_retried`
  (`runtime::tests::an_agent_retries_a_model_call_that_failed_mid_answer`,
  `runner::tests::model_nodes_and_routers_retry_a_call_that_failed_mid_answer`).
* **Tool settings** (`NodeCfg::tool_choice`, `parallel_tool_calls`; `nodegen::TOOL_SETTINGS_HELPER`, same text in
  `graphelier_run.py`): agents with tools get `_tool_options(..)` middleware, a drawn loop's Model node `_bind_tools(..)`. A
  forced choice stops applying once the latest message is a tool result, and never overrides a structured answer's own.
  `_tool_binding` turns the settings into `bind_tools` arguments for the model at hand: `none` is `{"type": "none"}` for Claude
  (`runner::tests::tool_settings_become_the_requests_the_providers_expect` compares the requests of both provider packages).
  `NodeCfg::model_args` is `extra=` of `_llm_options` (else `LLM_MODEL_ARGS`); `model::option_problems` refuses secrets.
* **Call limits** (`_call_limits(model, tools)`, `nodegen::CALL_LIMITS_HELPER`, same text in `graphelier_run.py`):
  `NodeCfg::max_model_calls` / `max_tool_calls` (0 = `LLM_MAX_MODEL_CALLS` / `LLM_MAX_TOOL_CALLS`, unset = no limit),
  per agent run; the model limit ends the agent with LangChain's "run limit (n/n)" message, the tool limit refuses
  further calls. On the last `max(3, limit // 10)` calls `_CallLimitWarning` appends a note to that request only
  (never to the state), so the agent answers before it is cut off
  (`runtime::tests::an_agent_near_its_model_call_limit_is_told_so`). `LLM_MAX_LOOKUPS` (no node setting, unset = off)
  adds `_LookupWarning`: after that many model calls in a row whose tool calls are all in `looks` (the reading templates of
  `tooltpl.rs`; any other name ends the streak, as does a message that is not a tool call or its result), the same kind of
  note asks for a test or the answer. A new template that only reads belongs in `looks`
  (`runtime::tests::an_agent_that_only_looks_things_up_is_told_to_act`). Test (limits and request
  options, module and runtime): `runner::tests::call_limits_and_request_options_come_from_the_node_or_the_environment`.
* **Model fallback** (`NodeCfg::fallback_models`, model refs; none = `LLM_FALLBACK_MODELS`, comma separated; unset =
  off):
  `_model_fallback(lambda name: init_chat_model(name, <the agent's options>), [..])` (`nodegen::MODEL_FALLBACK_HELPER`,
  same
  text in `graphelier_run.py`, `nodegen::model_call_of`) returns `[ModelFallbackMiddleware(..)]` or `[]`. Fallback models
  count in
  `model_vars` / `missing_env`. The mock model raises for a model name containing `unavailable`.
* **Approval of tool calls** (`NodeCfg::approve_tools`, a subset of `tools`; inspector "ask first"):
  `_tool_approval([..])`
  (`nodegen::TOOL_APPROVAL_HELPER`, same text in `graphelier_run.py`) adds `HumanInTheLoopMiddleware` (approve / edit /
  reject);
  An MCP server in the list stands for all its tools (`nodegen::approval_names`, `graphelier_run.approved_names`).
  `needs_checkpointer` (both sides) counts such agents and Tool nodes. The interrupt value is LangChain's HITL request, not text:
  `graphelier_run.is_approval` / `approval_text` (one readable question, shown by the Run tab and the exit-3 error) /
  `approval_answer` (a reply -> `{"decisions": [..]}`: approve / yes / ok, `{"args": {..}}` = edit, a decision list as
  is,
  anything else = reject with the reply as reason, empty = "not approved") are used by `graphelier_run.py run` (`--human`)
  and
  `tools/graphelier_runner.py` (in-app reply), never written into generated modules. The runtime marks such tools (`metadata`
  `graphelier_approval`, on a copy) so the mock model calls the first one once. Test (fallback and approval, runtime, module,
  CLI,
  in-app runner): `runner::tests::a_failing_model_falls_back_and_a_tool_call_waits_for_approval`.
* **Summarising** (`NodeCfg::summarize_after` / `summarize_keep`; 0 = `LLM_SUMMARIZE_AFTER` / `LLM_SUMMARIZE_KEEP`,
  unset = off /
  LangChain's keep): `_summarization(lambda: <model>, after, keep)` (`nodegen::SUMMARIZATION_HELPER`, same text in
  `graphelier_run.py`)
  returns `[_KeepTaskSummarization(model=.., trigger=("tokens", after), keep=("messages", keep),
  trim_tokens_to_summarize=None)]` or `[]`; the model is built only
  when it is on. The subclass exists because LangChain's default (summarise the last 4000 tokens, starting at a user
  message) dropped the task without a model call
  once tool results were large: keep all older messages in the summary call, the latest user message verbatim, and an
  error instead of an empty summary. Clearing (`_context_edits`) edits only the request, so the state keeps every
  tool result: "past `after`" is therefore the provider's reported `total_tokens` of the last call plus the messages
  since (the estimate of the whole history only when nothing was reported), and the summary call replaces the oldest
  tool output by a placeholder until its input fits `after`. Test (both features, module and runtime):
  `runner::tests::agents_answer_with_fields_and_long_conversations_are_summarised`.
* `NodeCfg.keep_tool_results` / `clear_after` (agents only; 0 = `LLM_KEEP_TOOL_RESULTS` / `LLM_CLEAR_AFTER`, unset there
  too = off / LangChain's trigger default): `_context_edits(keep, trigger)` (`nodegen::CONTEXT_EDITS_HELPER`,
  `graphelier_run._context_edits`: same rule), which returns `[ContextEditingMiddleware(edits=[_ChunkedClearToolUses(..)])]`
  or `[]`, so once the conversation passes `clear_after` (approximate) tokens, older tool results are replaced by a
  placeholder before each model call. `LLM_CLEAR_TOOL_INPUTS=1` (no node setting) also empties the arguments of the
  cleared calls (`clear_tool_inputs`; the class also empties Responses API `function_call` blocks). The edit is
  `_ChunkedClearToolUses` (`nodegen::CHUNKED_CLEAR_HELPER`, the same class as `graphelier_run.chunked_clear_edit`; a
  `runtime` test compares them): it clears **in chunks of N**, so between N and 2N recent results stay and the text sent
  changes only once every N tool results. The plain `ClearToolUsesEdit` changed the middle of the conversation on every
  call, which defeated the provider's prompt cache (a measured run: 119 calls re-read ~5.7M tokens uncached). Every
  model call re-sends the whole conversation, so in a tool-heavy run this is the biggest input-token saving (a long run
  measured 43M input tokens against 0.3M output). The prompts of such agents must tell the model to keep what it needs
  in its own notes. Test: `runner::tests::old_tool_results_are_cleared_before_the_model_call`.
* Agents are generated as `create_agent(init_chat_model(..), tools=[..])` wrapped in a node function
  (runner cached with `lru_cache`); the model call is created lazily so importing the module needs no key.
  Temperature is `Option`: unset means "provider default" (some models reject it).
* `nodegen::support_for(code, existing)` adds only the imports/helpers that are missing; export in patch
  mode puts it in front of new definitions at `defs_at`.

## Modules

### `src/model.rs`

Graph / Node / Edge / Rule / Kind / EdgeKind, validation (issues()), port geometry

### `src/nodegen.rs`

Python for nodes built in Graphelier: agent / router / tool / human functions, `@tool` defs, import lines + `_fmt` / `_text`
helpers (added only when missing from the target module)

## Drawn agent loop (`Kind::Model`, `Kind::ToolNode`)

A Model node is `_{ident}_llm()` (cached `init_chat_model(..)`, `.bind_tools([..])`) and a function that calls
`_model_step` (`nodegen::MODEL_STEP_HELPER`, same text in `graphelier_run.py`): system prompt + `state.messages` (+ the user
message unless the last message is a tool result), guardrails on the way in and out. A reply with tool calls goes to
`messages` only; a final reply also goes to `output_key`, and history is trimmed then. A Tool node is
`{ident} = _loop_tools(ToolNode([..]), [ask first], limit)` (`nodegen::LOOP_TOOLS_HELPER`, same text in
`graphelier_run.py`; the importer also reads a bare `ToolNode`), not a function of its own. It runs the calls inside
`_tools_see(state)`, interrupts with the same request shape as `HumanInTheLoopMiddleware` (so `is_approval` and the
buttons work), and answers refused or rejected calls with an error `ToolMessage`. The branch is an ordinary
Conditional. `Kind::takes_tools()` marks the kinds whose `cfg.tools` count. A Model node also takes fallbacks
(`_with_model_fallbacks`, on the runnable, not middleware), summarising and a model-call limit, both "per turn" =
since the last user message. `Graph::expand_agent` turns an AI agent into the loop, with a Merge before a router that followed the agent, and refuses what would be lost.

## History trimming and remaining steps

`use_history` agents return `_trim_history(state, new, keep_history, keep_history_tokens)` for `messages`
(`nodegen::TRIM_HISTORY_HELPER`, same function in `graphelier_run.py`): `REMOVE_ALL_MESSAGES` plus the latest ones once
the list passes a limit (`count_tokens_approximately` for tokens; the latest message stays). The token argument is
written only when the node sets it. A state
read of `remaining_steps` gets the type `RemainingSteps` (`model::REMAINING_STEPS`); it is left out of the default
input and writing it is an issue.

## Guardrails

`_guardrails(types, strategy, pattern)` is the first middleware of every agent (before summarising, so the summary
model sees redacted text). `nodegen::GUARDRAILS_HELPER` and `graphelier_run.py` hold the same text. It subclasses
`PIIMiddleware` to check **every** message of a call: the plain one checks only the latest user message and reply.

Beyond the middleware (`nodegen::GUARD_HELPER`, `_guard` / `_guard_value`, same text in `graphelier_run.py`): `_clean` also
cleans tool-call arguments; a history agent stores the guarded prompt; a structured answer is cleaned before it goes
into the state; `_model_step` stores the guarded prompt; `_ask_route` guards its prompt with the variables only. State
keys given to a run are left alone.

Outside the model, `graphelier_run.Scrubber` redacts the named kinds (LangChain's detectors, always `redact`) from the log,
events, summary and result, and `langfuse_callbacks` passes it as the Langfuse `mask`. Kinds come from
`LLM_PII_TYPES`, the definition's nodes, and `GRAPHLR_PII_REDACT`, which the app sets for the runner from the graph
(`runview.rs`; internal, not a user setting). The runner then turns token streaming off: a redactor cannot check
pieces. Test: `runner::tests::guarded_state_and_log_parallel_history_and_returned_keys`.

The request typed in the Run tab would reach the history from the app, which has no detectors. So when the runner gets
kinds (`runview::removes_personal_data`), the history's head has no input; the runner's `start` event carries the cleaned
one (`input`), which a replay shows as the request and a retry copies. A typed reply is saved as a placeholder. Test:
`app::smoke_tests::a_saved_run_keeps_the_request_without_personal_data`.

**History beside other writers** (`Graph::writes_history_beside` = `graphelier_run._history_beside`): replacing the whole
`messages` list would lose what the others add, so such a node never summarises, and trims with `beside=True`: one
`RemoveMessage` per message that falls off. Two nodes remove the same old ones, which `add_messages` refuses, so `State`
gets the reducer `_add_messages` (`needs_tolerant_history`; `TOLERANT_MESSAGES_TYPE`, which the importer reads back as
`MESSAGES_TYPE`). `trims_beside_by_id` (= `_trims_by_id`) rules that out for imported code (its `State` is not ours), a
`messages` field of another type, and a subgraph writing it beside (it returns its whole list, which would bring removed
messages back): there the node is generated without `_trim_history` (a Model node gets `keep = -1`), and a limit set on
it is an issue.
