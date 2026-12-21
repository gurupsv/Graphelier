# LangGraph / LangChain capabilities and what Relay builds from them

This is the analysis behind Relay's workflow authoring. It lists what LangGraph and LangChain
offer for building agent workflows, how each capability can be expressed in a visual editor, and
the status in this repository.

Source of truth: the APIs of the versions installed when this was written (`langgraph` 1.2.24,
`langchain` 1.5.2, `langchain-core` 1.8.4), read from the packages themselves
(`StateGraph.add_node` / `compile` signatures, `langgraph.types`, `langgraph.prebuilt`,
`langchain.agents.create_agent`), not from memory. Names move between releases; re-check before
relying on a detail.

Status key: **Done** = authorable in the UI, exported, and exercised by tests against real LangGraph ·
**Partial** = works for imported code or in a limited form · **Not yet** = analysed, not built.

## 1. The building blocks

| LangGraph / LangChain concept | What it is | Visual form | Status |
| --- | --- | --- | --- |
| `StateGraph(State)` + `TypedDict` state | Shared data every node reads and updates | **State & tools** tab: editable fields with types | **Done** |
| Reducers (`Annotated[list, operator.add]`, `add_messages`) | How concurrent/ repeated updates to a key merge | Type presets "chat messages" and "list (each node appends)"; any type text is accepted | **Done** |
| Node = function `state -> dict` | A step that returns state updates | Tool (Python step), Update state, AI agent, Human input, Merge blocks | **Done** |
| `START`, `END`, `add_edge` | Fixed flow | Start/End blocks, drag port to port | **Done** |
| Functional API (`@entrypoint`, `@task`) | Workflows as plain Python functions; order is control flow | Import only: tasks as nodes, dashed edges in first-call order, warnings | **Import done** (read-only picture; no authoring, branches and loops not drawn) |
| Fan-out (several edges from one node) | Parallel branches in the same superstep | Several edges from one output port | **Done** |
| `add_edge([a, b], c)` | Wait for all listed sources | Edge inspector: "After ALL joined sources finish" | **Done** |
| `add_conditional_edges(src, router, path_map)` | Route by a function's return value | Decision block, one output port per branch | **Done** |
| Router that asks a model | LLM classifies the input and picks a route | Decision block mode "By asking a model" | **Done** |
| `init_chat_model("provider:model")` | One entry point for Anthropic, OpenAI, Groq, … | Model field with suggestions; any `provider:model` string | **Done** |
| `create_agent(model, tools=…)` | Tool-calling agent loop (the successor of `create_react_agent`) | AI agent block: model, system prompt, user message, temperature, tools, history | **Done** |
| `@tool` functions | Python the model may call | Tools list (blank / calculator / time / fetch URL), per-agent checkboxes; built-in `bash` (shell commands) and `codegraph` (code search) tools, both working in the project directory; per tool: parameter descriptions (`Annotated`), read-only access to the workflow state, errors returned to the model | **Done** (no async tools, no artifacts / content blocks) |
| Prompt templating | Insert state into prompts | `{state.key}` placeholders (resolved by a small generated helper) | **Done** |
| `interrupt()` + `Command(resume=…)` | Human-in-the-loop: pause, wait, resume | Human input block; the Run tab shows the question and a reply box | **Done** |
| `interrupt_before` / `interrupt_after` | Static breakpoints | "Pause before/after this node" in the inspector; Run tab Continue button | **Done** |
| Checkpointer (`InMemorySaver`) + `thread_id` | Saves progress; required for the two rows above | Workflow setting (forced on when needed) | **Done** (in memory) |
| `RetryPolicy`, `CachePolicy`, `defer`, `error_handler` | Retry with backoff, reuse results, run last, recover from a failure | Inspector "Reliability & debugging": attempts, waits, backoff, jitter, retry-on exceptions; cache + lifetime; run last; on failure go to a node with the error in a state key | **Done** (timeouts are Relay's own `_bounded`, not `TimeoutPolicy`: graphs stay synchronous) |
| Async nodes (`async def`) | Steps that await async clients | Python step option "Async code" | **Done** (run through a synchronous entry, so `app.invoke()` still works) |
| `init_chat_model(.., timeout=, max_retries=)` | Request timeout and provider-level retries of every model call | `LLM_TIMEOUT` / `LLM_MAX_RETRIES` in the Environment table | **Done** (workflow wide) |
| `recursion_limit` | Stops runaway loops | Workflow setting; passed to every run | **Done** |
| Loops (edge pointing back) | Review/revise cycles | Back edges are routed around the nodes and validated | **Done** |
| Streaming (`stream_mode="updates"`) | Per-node progress | Run tab log, node badges, Run data in the inspector | **Done** |
| Async tools (`async def` + `@tool`) | Tools that await async clients | Tool option "Async body" | **Done** (agents call them through a synchronous entry) |
| Token streaming (`stream_mode="messages"`) | See a model reply while it is written | "model is writing…" under the running node in the Run tab (in-app runs; `RELAY_STREAM_TOKENS=0` turns it off) | **Done** (not saved in history; async nodes and custom stream events still to do) |
| Live run detail (callbacks) | See which node is running and its model and tool calls | Run tab log, animated running node on the canvas, per-node time/tokens in the badge tooltip | **Done** |
| Tracing / observability (Langfuse) | See every node, LLM and tool call of a run | `LANGFUSE_*` variables in Environment; the runner attaches the Langfuse callback handler (runs from Relay only) | **Done** |
| Import of existing code | Read `StateGraph` code, keep function bodies, patch only the wiring | Open `.py`; Export writes `<name>.relay.py` | **Done** (see README) |
| `Command(goto=…, update=…)` | A node decides the next node and updates state at once | An Update-state node with "Pick the next node here": branches with conditions, one output each; agent handoffs (`transfer_to_<node>` tools, `Command.PARENT`); imported code shows them as dashed edges | **Yes** (hand-written `Command` code stays display-only) |
| `Send(node, payload)` map-reduce | Dynamic parallel fan-out over a list | A Conditional in "Once for each item of a list" mode: list key, item key, first branch = workers, default = empty list; the payload is the whole state plus the item | **Yes** |
| Subgraphs (a compiled graph as a node) | Reuse and nest workflows | "Subgraph" block running another project folder, with key mapping; embedded in exported Python, loaded by the runtime; compiled subgraphs recognised on import | **Done** (no drill-down view of a subgraph's own steps in the run log; checkpoints of a subgraph are not separately namespaced) |
| `response_format` / structured output | Typed model replies | "Answer with fields" on the agent (str, int, float, bool, list[str]); the output key holds a dict | **Yes** (flat fields only) |
| Agent middleware (`create_agent(middleware=…)`) | Summarisation, guardrails, human approval of tool calls, model fallback | Summarisation, model fallback, approval of tool calls ("ask first") and clearing of old tool results on the agent (node → `LLM_*` variable → off) | **Partial** (no guardrails, call limits, PII redaction yet) |
| `BaseStore` (long-term memory) | Cross-thread memory | Store setting + read/write blocks | **Not yet** |
| Durable checkpointers (SQLite / Postgres) | Resume after a restart | Setting with a path/URL | **Not yet** |
| `cache_policy`, `TimeoutPolicy`, `error_handler`, `defer=True` | Per-node caching, time limits, fallbacks, deferred execution | Extra rows in "Reliability" | **Not yet** |
| `input_schema` / output schema / `context_schema` | Narrow what a node sees; runtime context | State tab sections | **Not yet** |
| `ToolNode` + `tools_condition` (explicit ReAct loop) | Show the agent↔tools loop as nodes | Agent "expanded" view | **Not yet** (agents embed the loop via `create_agent`) |
| MCP servers as tools | Tools from external servers | MCP servers (stdio / streamable HTTP) in State & tools, enabled per agent; `langchain-mcp-adapters` | **Done** (tools only: no MCP resources, prompts or sampling; no server-side OAuth flow) |
| Multi-agent patterns (supervisor, hand-off, swarm) | Several agents coordinating | Templates built from the blocks above | **Not yet** (the blocks already express a supervisor: LLM router → agents → back) |
| Time travel, edit-and-resume from a checkpoint | Debug and fork runs | Run history with checkpoints | **Not yet** |
| Tracing (LangSmith), deployment (LangGraph Server) | Operations | Settings + export targets | **Not yet** |

## 2. Design decisions

* **Generated code is plain LangGraph.** Nothing in the exported file imports Relay. Agents are
  `create_agent(init_chat_model(...))` inside a node function, so every LangChain provider works and
  the code is what a person would write.
* **The project file is the source of truth for graphs built in Relay** (`*.relay.json`). Python is
  generated from it. For graphs *imported* from Python, the Python stays the source of truth and Relay
  only patches the wiring (unchanged behaviour).
* **A decision block is a router function between two nodes**, as before. It now has two modes: rules
  (Python conditions over `state.key`) or a model that must answer with a branch name.
* **State keys are inferred** from everything a node reads or writes (output keys, `{state.x}`
  placeholders, rule conditions) and added to the generated `State` class, so a new user does not have
  to declare them first.
* **Running uses the user's own Python** (`tools/relay_runner.py`, embedded in the binary): the app
  never executes workflow code itself, a crash can't take the editor down, and the run uses the user's
  installed `langgraph` version. An offline mock model makes it possible to test the flow without keys.
* **Validation before running.** The status bar and Run refuse graphs with unconnected outputs,
  unreachable nodes, invalid or duplicate Python names, agents without a model/output key, unknown
  tools, and duplicate branch names.

## 3. Suggested next steps (in order of value)

1. More agent middleware: tool / model call limits, guardrails, PII redaction.
2. Subgraph block and project templates (supervisor, RAG, reflection loop).
3. Time travel over saved runs (durable checkpointers are done: `CHECKPOINT_URL`).
4. Auto-layout button for authored graphs, left-to-right orientation.

## 4. Known limits of the current implementation

* Verified with a **mock** model. Real provider calls rely on LangChain's `init_chat_model` and
  the user's API keys; they have not been run in this repository's tests.
* The mock router always picks the first route, so tests exercise one branch per run; branch
  logic for rule routers is covered by generated-code tests and by the real run of the demo project.
* Imported graphs: settings (checkpointer, recursion limit) are not applied, because Relay keeps the
  original `compile()` call; new nodes added to an imported graph are generated with their imports.
* No undo/redo; saving an imported graph as `.relay.json` stores the structure only.
