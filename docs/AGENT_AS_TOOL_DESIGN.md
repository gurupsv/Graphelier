# Agent as a tool (sub-agents): design sketch

Status: work steps 1 to 4 are built.

## Goal

An agent asks another agent to do a task and gets back only the answer. The sub-agent starts with an
empty conversation, so its reading and tool calls never fill the caller's context.

This differs from a handoff (`transfer_to_<node>`), where the caller stops and the graph moves on.

## What the user does

A sub-agent is an ordinary **AI agent block**. On the calling agent, the inspector gets a list
"Agents it may ask" (like handoffs). The sub-agent gets one new field, "When to ask it", which becomes
the tool description.

An agent that is only asked needs no edges. It is drawn on the canvas with a dotted "asks" line from
each caller (display only).

## Model

* `NodeCfg::subagents: Vec<String>` (idents, on the caller) and `NodeCfg::ask_description` (on the
  callee). Written to project files only when set.
* A **helper** is an agent that is named in some `subagents` and has no edges. It is not added to the
  graph (`add_node`), and the "unreachable" and "unconnected output" checks skip it.
* An agent that is wired into the graph may also be asked. It is then both a node and a tool.

## Behaviour

The caller gets a tool `ask_<ident>(task: str) -> str`. Each call:

1. builds the sub-agent's system prompt and prompt from the **current state** (`{state.key}` and
   context keys work as they do today),
2. appends `## Task` with `task` to the user message,
3. runs it with its own model, tools, limits, clearing and fallback settings,
4. returns its final text, or its answer fields as JSON.

It writes **nothing** to state. Its output key, "use history" and "continue its own conversation" are
ignored when it is asked, and the output key is not required for a helper.

Several `ask_*` calls in one model turn run in parallel, like other tool calls. The caller's tool call
limit bounds how often it can ask.

## Generated code

Agent construction moves into a cached factory, shared by the node and the tool:

```python
@lru_cache(maxsize=None)
def _researcher_agent():
    return create_agent(init_chat_model(...), tools=[...])


@tool("ask_researcher", description="Finds facts in the repository.")
def ask_researcher(task: str) -> str:
    state = _state()
    prompt = _fmt("...", state) + "\n\n## Task\n" + task
    result = _researcher_agent().invoke({"messages": [SystemMessage("..."), HumanMessage(prompt)]})
    return _text(result["messages"][-1].content)
```

The caller runs inside `_tools_see(state)` (the existing state-reading mechanism).
`tools/graphelier_run.py` does the same in `agent_node`. Callees are built before callers.

## Checks (same text in `issues()` and `problems_of`)

* The name is an existing AI agent built in Graphelier, not itself, listed once.
* No cycles (A asks B asks A). Chains without a cycle are allowed.
* `ask_<ident>` does not clash with a workflow tool.
* An asked agent has a description.
* An asked agent has no handoffs (`Command.PARENT` would target the wrong graph) and no "ask first"
  tools (see below), whether or not it is also a node.
* A helper has no retry, cache, timeout, failure or pause settings.

## Limits of the first version

* **No approval inside a sub-agent.** An interrupt there resumes by re-running the whole caller node,
  including sub-agents that already finished.
* **No saved sub-agent conversation.** Every call starts fresh.
* **A node retry repeats every sub-agent call.**
* **Errors fail the node**, as with any tool that does not return errors to the model.
* **Importing** hand-written agent-as-tool code is not recognised; it stays ordinary tool code.

## Run log

Without extra work, a sub-agent's model and tool calls are all attributed to the calling node. With
parallel calls they interleave and the turn rows become hard to read. So the tracer adds an `agent`
field (the sub-agent's ident, plus the outer tool call's run id) to `llm_*` and `tool_*` events, and
the log nests them under the `ask_*` call. Older logs without the field look as they do today.

## Work order

1. Model, checks, schema, project files (`model.rs`, `projectdir.rs`).
2. Generator and runtime, with a `RUNTIME_VERSION` bump (`nodegen.rs`, `export.rs`, `graphelier_run.py`).
   The mock model calls an `ask_*` tool that the prompt names, as for handoffs. Test both paths with
   real LangGraph, and run `tools/check_authoring.py`.
3. Inspector list and canvas line (`inspector.rs`, `canvas.rs`).
4. Nested run log (`graphelier_run.py` tracer, `runview.rs`, `runturn.rs`).

Steps 1 to 3 give a usable feature; step 4 makes it pleasant to debug.

## Verified before building (LangGraph 1.2.24, LangChain 1.5.2)

* Parallel tool calls that each run a nested agent run concurrently, each with a fresh conversation,
  with and without a checkpointer (also on a second run of the same thread).
* The context variable behind `_state()` is visible two agents deep.

## Open choice

A sub-agent could instead be a whole **project folder** (like the Subgraph block). That reuses more
across projects but needs a task-in / answer-out key mapping. It can be added later on top of the same
`ask_*` tool.
