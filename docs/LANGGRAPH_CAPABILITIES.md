# LangGraph / LangChain capabilities and what Graphelier builds from them

This is the analysis behind Graphelier's workflow authoring. It lists what LangGraph and LangChain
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
| Functional API (`@entrypoint`, `@task`) | Workflows as plain Python functions; order is control flow | Import only: tasks as nodes, dashed edges following calls, branches and loops | **Import done** (read-only picture; no authoring) |
| Fan-out (several edges from one node) | Parallel branches in the same superstep | Several edges from one output port | **Done** |
| `add_edge([a, b], c)` | Wait for all listed sources | Edge inspector: "After ALL joined sources finish" | **Done** |
| `add_conditional_edges(src, router, path_map)` | Route by a function's return value | Decision block, one output port per branch | **Done** |
| Router that asks a model | LLM classifies the input and picks a route | Decision block mode "By asking a model" | **Done** |
| `init_chat_model("provider:model")` | One entry point for Anthropic, OpenAI, Groq, … | Model field with suggestions; any `provider:model` string | **Done** |
| `create_agent(model, tools=…)` | Tool-calling agent loop (the successor of `create_react_agent`) | AI agent block: model, system prompt, user message, temperature, tools, history | **Done** |
| `@tool` functions | Python the model may call | Tools list (blank / time / fetch URL, project file, shell and code-graph templates), per-agent checkboxes; per tool: parameter descriptions (`Annotated`), read-only access to the workflow state, errors returned to the model, a list of content blocks (text, images) as the result | **Done** (the run log shows only the text of such a result) |
| Prompt templating | Insert state into prompts | `{state.key}` placeholders (resolved by a small generated helper) | **Done** |
| `interrupt()` + `Command(resume=…)` | Human-in-the-loop: pause, wait, resume | Human input block; the Run tab shows the question and a reply box | **Done** |
| `interrupt_before` / `interrupt_after` | Static breakpoints | "Pause before/after this node" in the inspector; Run tab Continue button | **Done** |
| Checkpointer (`InMemorySaver`) + `thread_id` | Saves progress; required for the two rows above | Workflow setting (forced on when needed); in memory unless `CHECKPOINT_URL` is set | **Done** |
| `RetryPolicy`, `CachePolicy`, `defer`, `error_handler` | Retry with backoff, reuse results, run last, recover from a failure | Inspector "Reliability & debugging": attempts, waits, backoff, jitter, retry-on exceptions; cache + lifetime; run last; on failure go to a node with the error in a state key | **Done** (timeouts are Graphelier's own `_bounded`, not `TimeoutPolicy`: graphs stay synchronous) |
| Async nodes (`async def`) | Steps that await async clients | Python step option "Async code" | **Done** (run through a synchronous entry, so `app.invoke()` still works) |
| `init_chat_model(.., timeout=, max_retries=)` | Request timeout and provider-level retries of every model call | `LLM_TIMEOUT` / `LLM_MAX_RETRIES` in the Environment table | **Done** (workflow wide) |
| `recursion_limit` | Stops runaway loops | Workflow setting; passed to every run | **Done** |
| Loops (edge pointing back) | Review/revise cycles | Back edges are routed around the nodes and validated | **Done** |
| Streaming (`stream_mode="updates"`) | Per-node progress | Run tab log, node badges, Run data in the inspector | **Done** |
| Async tools (`async def` + `@tool`) | Tools that await async clients | Tool option "Async body" | **Done** (agents call them through a synchronous entry) |
| Token streaming (`stream_mode="messages"`) | See a model reply while it is written | "model is writing…" under the running node in the Run tab (in-app runs; `GRAPHLR_STREAM_TOKENS=0` turns it off) | **Done** (not saved in history; the runtime and generated code do not stream) |
| Live run detail (callbacks) | See which node is running and its model and tool calls | Run tab log, animated running node on the canvas, per-node time/tokens in the badge tooltip | **Done** |
| Tracing / observability (Langfuse) | See every node, LLM and tool call of a run | `LANGFUSE_*` variables in Environment; the runner attaches the Langfuse callback handler (Graphelier runs, the project runner, and an exported module whose workflow declares the key) | **Done** |
| Import of existing code | Read `StateGraph` code, keep function bodies, patch only the wiring | Open `.py`; Export writes `<name>.graphelier.py` | **Done** (see [the import guide](guide/import-export.md)) |
| `Command(goto=…, update=…)` | A node decides the next node and updates state at once | An Update-state node with "Pick the next node here": branches with conditions, one output each; agent handoffs (`transfer_to_<node>` tools, `Command.PARENT`); imported code shows them as dashed edges | **Yes** (hand-written `Command` code stays display-only) |
| `Send(node, payload)` map-reduce | Dynamic parallel fan-out over a list | A Conditional in "Once for each item of a list" mode: list key, item key, first branch = workers, default = empty list; the payload is the whole state plus the item | **Yes** |
| Subgraphs (a compiled graph as a node) | Reuse and nest workflows | "Subgraph" block running another project folder, with key mapping; embedded in exported Python, loaded by the runtime; compiled subgraphs recognised on import | **Done** (the run log shows its steps; checkpoints of a subgraph are not separately namespaced) |
| Custom stream events (`get_stream_writer`) | A node publishes its own progress | `event · …` lines in the Run tab; printed by the runtime | **Done** |
| `response_format` / structured output | Typed model replies | "Answer with fields" on the agent (text, numbers, yes/no, lists, choices, nested objects); the output key holds a dict | **Yes** |
| Agent middleware (`create_agent(middleware=…)`) | Summarisation, guardrails, call limits, human approval of tool calls, model fallback | Summarisation, model fallback, approval of tool calls ("ask first"), model and tool call limits, and clearing of old tool results (node → `LLM_*` variable → off) | **Partial** (guardrails for personal data and a blocked pattern; no custom middleware) |
| `BaseStore` (long-term memory) | Cross-thread memory | Store setting + read/write blocks | **Not yet** |
| Durable checkpointers (SQLite / Postgres) | Resume after a restart | `CHECKPOINT_URL` in the Environment table; the runtime resumes with `--thread-id` / `--resume` | **Done** (in-app runs never write checkpoints to disk) |
| `input_schema` / output schema / `context_schema` | Narrow what a node sees; runtime context | State tab sections | **Not yet** |
| `ToolNode` + `tools_condition` (explicit ReAct loop) | Show the agent↔tools loop as nodes | *Model* and *Tool node* blocks | **Done** (placed by hand, or with *Expand into a loop* on an AI agent) |
| MCP servers as tools | Tools from external servers | MCP servers (stdio / streamable HTTP) in State & tools, enabled per agent; `langchain-mcp-adapters` | **Done** (resources and prompts as tools; no sampling, no OAuth flow) |
| Multi-agent patterns (supervisor, hand-off, swarm) | Several agents coordinating | Hand-offs on the agent; a supervisor can be wired as LLM router → agents → back; no templates | **Partial** |
| Agent as a tool (sub-agents) | An agent calls another agent and gets only its result | "Agents it may ask" on the agent: `ask_<agent>(task)` tools | **Done** (no approval inside a sub-agent) |
| `max_concurrency` | Cap how many parallel branches run at once | *Parallel limit* on the Workflow page, or `GRAPHLR_MAX_CONCURRENCY` | **Done** (not for Functional API workflows, which would deadlock under it) |
| Time travel, edit-and-resume from a checkpoint | Debug and fork runs | Saved run history (view, compare); retry from a node while an in-app run's process is alive | **Partial** (no forking or editing state from a saved run) |
| Tracing (LangSmith), deployment (LangGraph Server) | Operations | Project folders can include `langgraph.json` for `langgraph dev` and a GitHub Actions workflow; tracing is Langfuse (see above) | **Partial** (LangSmith only outside the app, through its own `LANGSMITH_*` variables; no OpenTelemetry) |

### Graphelier's own features around them

Not LangGraph concepts, but part of what a workflow gets. Details: `docs/USER_FEATURES.md`.

| Feature | What it gives |
| --- | --- |
| Project folders + standalone runtime | A workflow as text files, run without Graphelier (`runner/graphelier_run.py`), with optional GitHub Actions and `langgraph.json` |
| Pause, step, retry | Debugging an in-app run (IDE only; the standalone runtime ignores them) |
| Run history, timeline, compare, Run viewer | Saved runs to inspect and measure against each other |
| Profiles and environment | Per-setup variables, secrets, Mock / Live and Python |
| Tool library, tool package, team sharing | Reuse tools and MCP servers across workflows and people |
| Ready-made project tools, `codegraph` | File, git, shell and code-search tools for coding agents |
| Safety in runs | Secrets scrubbed from output; repeat detection and auto-stop |
| Model options | Reasoning effort, Responses API, fallbacks, summarising, history trimming, `status(..)` routing, resumed agent conversations |

## 2. Design decisions

* **Generated code is plain LangGraph.** Nothing in the exported file imports Graphelier. Agents are
  `create_agent(init_chat_model(...))` inside a node function, so every LangChain provider works and
  the code is what a person would write.
* **The project is the source of truth for graphs built in Graphelier** (a project folder; older
  single `*.graphelier.json` files still open). Python is generated from it. For graphs *imported* from Python, the Python stays the source of truth and Graphelier
  only patches the wiring (unchanged behaviour).
* **A decision block is a router function between two nodes**, as before. It now has two modes: rules
  (Python conditions over `state.key`) or a model that must answer with a branch name.
* **State keys are inferred** from everything a node reads or writes (output keys, `{state.x}`
  placeholders, rule conditions) and added to the generated `State` class, so a new user does not have
  to declare them first.
* **Running uses the user's own Python** (`tools/graphelier_runner.py`, embedded in the binary): the app
  never executes workflow code itself, a crash can't take the editor down, and the run uses the user's
  installed `langgraph` version. An offline mock model makes it possible to test the flow without keys.
* **Validation before running.** The status bar and Run refuse graphs with unconnected outputs,
  unreachable nodes, invalid or duplicate Python names, agents without a model/output key, unknown
  tools, and duplicate branch names.

## 3. Suggested next steps (in order of value)

Open work is listed in [PENDING_WORK.md](../PENDING_WORK.md). By value: project templates (supervisor, RAG, reflection
loop); long-term memory (`BaseStore`), input / output / context schemas; time travel over saved runs.

## 4. Known limits of the current implementation

* Verified with a **mock** model. Real provider calls rely on LangChain's `init_chat_model` and
  the user's API keys. The test that makes them is opt-in (`docs/agents/running.md`); it passes with
  Anthropic and OpenAI (one small model each, 30 December 2026).
* The mock router always picks the first route, so tests exercise one branch per run; branch
  logic for rule routers is covered by generated-code tests and by the real run of the demo project.
* Imported graphs: settings (checkpointer, recursion limit) are not applied, because Graphelier keeps the
  original `compile()` call; new nodes added to an imported graph are generated with their imports.
* Guardrails do not cover state keys, LangSmith traces (outside the app) or what the user's own code prints.
* A drawn agent loop (Model / Tool node) has fewer options than an AI agent.
* Undo / redo covers the graph only and is not saved with the project; saving an imported graph as
  `.graphelier.json` stores the structure only.
