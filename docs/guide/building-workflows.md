# Building workflows

How to draw a workflow and configure its blocks. For tools and MCP servers see [Tools](tools.md); for running and
debugging see [Running and debugging](running.md).

- [Workflows and tabs](#workflows-and-tabs)
- [Drawing the graph](#drawing-the-graph)
- [AI agent](#ai-agent)
- [The agent loop as blocks: Model and Tool node](#the-agent-loop-as-blocks-model-and-tool-node)
- [Conditional: choosing a path](#conditional-choosing-a-path)
- [Letting a step pick the next node](#letting-a-step-pick-the-next-node)
- [Subgraph](#subgraph)
- [Reliability settings (any block)](#reliability-settings-any-block)
- [Name and version](#name-and-version)
- [Workflow state](#workflow-state)
- [Models and providers](#models-and-providers)
- [Shared instructions](#shared-instructions)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Example: the dev pipeline](#example-the-dev-pipeline)
- Reference: [Block types](../reference/block-types.md), [Keyboard shortcuts](../reference/keyboard-shortcuts.md)

## Workflows and tabs

Each open workflow has its own tab above the canvas. The graph, selection, zoom, unsaved state and run belong to the
tab, and a run keeps going while you work in another one. The window's title names the workflow in front.

| Action | How |
| --- | --- |
| New workflow | `Ctrl/Cmd+N` or **+**. Give a name and a folder, or choose **Choose a folder later** for an untitled tab. |
| Open | **Open** > **File…** or **Folder…**, `Ctrl/Cmd+O` (file), `Ctrl/Cmd+Shift+O` (folder), or drop a `.py` or `.graphelier.json` file on the window. |
| Reopen a recent workflow | **Open** lists up to 10 by name; hover one for its path. |
| Close | `Ctrl/Cmd+W` or **×**. Graphelier asks first when there are unsaved changes. |
| Switch tabs | `Ctrl+Tab` / `Ctrl+Shift+Tab`. Drag a tab to reorder it. |

A file that is already open is shown in its existing tab. When the recent list is empty it offers two built-in examples,
**Dev pipeline** and **WeatherHelper**, as editable copies in the `examples` folder beside the settings file.

Closing a tab or the window with unsaved changes asks first, also for `Cmd+Q` on macOS. *Quit* in the macOS Dock does not
ask.

## Drawing the graph

1. **New** gives an empty canvas with Start and End. Until you change it, a card in the middle offers an example and a
   `.py` file to open.
2. Drag a block from the library, or click it to place it in the centre of the view. `/` searches the library.
3. Drag from a block's output port to another block's input port. With the Connect tool you can drag from anywhere on
   a block.
4. Select a block to configure it in the inspector. A number you have not set reads **Default** (or *Off*, *No limit*,
   *No expiry*), and the text beside it names the variable that then applies. **Expand** opens a prompt or code field in
   a large window.
5. Watch the status bar: it counts unconnected outputs, unreachable nodes, invalid or duplicate names, agents without a
   model or output key, unknown tools, a missing shared instructions file and more. Click the count to list them, and
   click one to go to the block or the setting it is about. A block with a problem carries a warning triangle.

**Joining parallel branches.** Click an edge to choose when its target runs: *as soon as the source finishes* or *after
all joined sources finish*.

**Moving around.** Drag the background, scroll, or use the Pan tool to pan. Zoom with Ctrl+scroll, pinch or the zoom
box. There is a fit-to-view button, and while part of the graph is out of sight
a minimap you can click or drag (not on a narrow canvas). Blocks you drag, add or paste land with
their middle on a 16 px grid; click **Snap on** in the status bar to switch that off. Zoomed out below
60%, blocks show a readable name and their icon, or a bar in the icon's colour where both do not fit. Point at a block
whose name ends in an ellipsis to read it in full.

**Selecting several blocks.** Use Shift/Cmd+click, or Shift+drag on the background. You can move, delete, copy, cut,
paste (also into another tab) and duplicate them together. `Ctrl/Cmd+F` finds a block by name.

**Reading the lines.** An arrowhead shows where each line goes. Lines go round the blocks in their way. Point at a
block, or select it, to highlight its lines and fade the others. A line that returns four or more steps is shown as a
**back to X** tag; point at it to see the line. Dashed lines are decided at run time: a *goto*, or a handoff, labelled
**hands off**. A line with short dashes ending in a dot, with no arrowhead, goes to an agent that may be asked; the
answer comes back to the agent that asked.

**Automatic layout**

- **Auto-layout** arranges all blocks. Straight runs of more than 8 blocks are folded into columns.
- **Top to bottom / Left to right** turns the flow and arranges again. It is saved with the workflow and does not
  affect the code. Auto-layout suggests the other direction when the graph would fit clearly larger that way.
- With two or more blocks selected, the button becomes **Arrange selection** and moves only those.
- **Align to grid** keeps your arrangement and moves each block (or only the selected ones) to the nearest place on the
  grid. Lines that were nearly straight become straight. It is greyed out when everything is on the grid.

**Panels.** Drag the edge of the library or inspector to resize it (double-click for the usual width). The button in its
corner hides it. Graphelier remembers both.

## Block types

Each block in the library is listed, with what it does and where it is explained, in [Block types](../reference/block-types.md).

## AI agent

**The basics.** Set the model (`provider:model`), system prompt, user message, temperature, tools and conversation
history, and the state key that receives the answer. Write `{state.key}` in the message to insert a state value.

Each setting below is set on the node. Where a setting also has an environment default, the node's value wins; with
neither, the feature is off or the provider's default applies. The defaults are listed in the
[environment reference](../reference/environment.md).

### What the agent sees and returns

- **Context from earlier steps.** Tick the outputs of other steps to add them under the message as labelled sections.
  Empty ones are left out.
- **Answer with fields.** Gives a structured answer. A field can be `str`, `int`, `float`, `bool`, `list[str]`, a choice
  (`enum:pass|fail`), `object` or `list[object]`, with an optional description, and can be optional. `address.city` is a
  field inside the object `address`. The model answers through a tool (LangChain `response_format`), and the output key
  holds a dict, so a rule can read `state.judgement["score"]`. Mock runs fill each field with a placeholder.
- **Continue its own conversation when a loop comes back.** For an agent a loop sends work back to, such as a developer
  after a failed test. The next visit continues where it left off instead of reading the same files again. The
  conversation is kept in `state.<ident>_conversation`.

### Working with other agents

**Sub-agents** (*Agents it may ask*): the agent gets one `ask_<agent>(task)` tool per chosen agent.

- The asked agent starts with an empty conversation, returns only its answer and writes nothing to state, so its reading
  stays out of the caller's context.
- Give it a *When to ask it* text. An agent that is only asked needs no edges.
- It can ask further agents, but not in a cycle, and cannot hand off or have "ask first" tools.
- In the run log, open the turn with the `ask_` call to see the sub-agent's own model and tool calls.

**Handoffs** (*Can hand off to*): the agent gets one `transfer_to_<node>(task)` tool per chosen node.

- Calling it ends the agent and the run continues at that node, with the task in the agent's output key
  (`Command(goto=…, graph=Command.PARENT)`).
- A node reached only by handoffs needs no edge.
- Tell the agent in its prompt when to hand off.

In mock runs, an agent whose prompt names an `ask_` or handoff tool calls the first one named.

### Approving tool calls

Tick **ask first** next to a tool, or an MCP server, and every call waits for your approval (LangChain
`HumanInTheLoopMiddleware` in an agent). The Run tab offers **Approve** and **Reject**; what you typed is the reason for a
rejection. Several calls in one turn are answered one by one, then **Send choices**.

You can also reply in text:

| Reply | Effect |
| --- | --- |
| `approve` or `yes` | Run the call. |
| `{"args": {...}}` | Run it with other arguments. |
| Anything else | Reject it. The model reads your reply as the reason. |

Outside Graphelier the run stops with exit code 3 unless `--human` answers it: see
[Human input in unattended runs](projects.md#human-input-in-unattended-runs). In mock runs the agent calls such a tool
once, so you can try the step offline.

### Limits, fallbacks and request options

- **Limits and request options** (folded under the model): model and tool calls per run, longest answer, timeout,
  retries, `top_p` and seed. The model-call limit ends the agent's run after that many calls, and on the last
  calls before it (three, or a tenth of the limit) the agent is told to give its answer; the tool-call limit
  refuses further tool calls (LangChain `ModelCallLimitMiddleware` and `ToolCallLimitMiddleware`).
- **Agents that only keep reading:** with a lookup limit of 25, an agent whose last 25 model calls only read or searched
  is told to test an idea or give its answer. The note goes with every call until it does; nothing is refused. Only
  Graphelier's own reading tools count, so a call to a tool of your own starts the count again. Off when unset.
- **Errors in the middle of an answer:** an agent sends a model call again when it fails after the answer started (a
  server error in the stream, a dropped connection), and keeps its conversation. It tries as often as the retries
  setting says, else the provider's default, waiting 5, 20, then 60 seconds. Each failure shows in the run log.
  Model nodes and LLM routers do the same.
- **Fallback models:** when a call fails (an outage, or a rate limit after its retries), the same call goes to each
  listed model in turn. Use `provider:model` or `$VARIABLE` (LangChain `ModelFallbackMiddleware`). In mock runs a model whose name contains `unavailable`
  fails, so you can try this offline.
- **Tool choice, parallel calls and provider arguments.** A forced choice (`required` or a tool name) holds until the
  first tool result, so the agent can still answer. `none` lets the agent see its tools but not call them. Keys and tokens are refused in provider arguments.
- **Reasoning effort:** `none`, `minimal`, `low`, `medium`, `high`, `xhigh` or `max`. Providers reject levels they do not
  know (OpenAI: `none` to `xhigh`; Anthropic: `low` to `max`). A lower effort for routers and summary steps saves time.

### Keeping long conversations small

- **Summarise after** N tokens, **keeping the last** M messages. Older messages are replaced by a summary the agent's own
  model writes (LangChain `SummarizationMiddleware`, one extra call each time).
  - N is compared with what the model was actually sent: the token count the provider reports, plus what was added since.
    Tool results already cleared do not count. A provider that reports no usage is judged by an estimate.
  - The latest user message is kept word for word.
  - The oldest tool output is left out of the summary request if the history would not fit in N.
  - A summary that comes back empty stops the run.
- **Keep last tool results.** Past a token limit, older tool results are replaced by a short note before each model call.
  Off by default. `LLM_CLEAR_TOOL_INPUTS=1` (see the [reference](../reference/environment.md#limits-and-long-conversations))
  also empties the arguments of those calls: requests get smaller, but the model
  can no longer see what it sent.
- **Keep conversation history**, *keeping at most* N messages, removes older ones from `state.messages`. *History token
  limit* does the same by size (`LLM_HISTORY_TOKENS` when unset): about that many tokens are kept, and always the latest
  message.
  - A node that writes the history beside another one (parallel branches, or once per item) removes the old messages one
    by one, so the others' messages stay. The history can pass the limit by what the others added, until the next node
    trims it. The exported `State` then uses its own reducer, `_add_messages`, which accepts a message being removed
    twice.
  - Such a node never trims in code imported from Python, with a `messages` field of another type, or beside a subgraph
    that writes the history. A number set there is reported as a problem.

### Guardrails

Guardrails keep personal data from the model and can stop a run.

- Personal data (`email`, `credit_card`, `ip`, `mac_address`, `url`) is redacted, masked, hashed or refused in every
  message the agent's model is given or answers with.
- A regular expression can stop the run.
- Tool-call arguments, structured answers and the history the node writes are covered too. LLM routers follow the
  variables.
- The chosen kinds are also redacted from run logs, saved runs (your request too; replies to a paused run are left
  out), CI output and Langfuse traces. Live text is then off.

State keys keep what a run was given, so tools and Python steps still see it.

## The agent loop as blocks: Model and Tool node

Use these blocks when you need to see or change the steps inside an agent.

- **Model** makes one call over `state.messages` with the ticked tools attached.
- **Tool node** runs the calls the reply asked for (LangGraph `ToolNode`) and adds the results to `state.messages`.

To build the loop:

1. Wire Start → Model → Conditional.
2. Give one branch the rule `state.messages[-1].tool_calls` and connect it to the Tool node.
3. Connect the Tool node back to the Model, and the default branch to whatever comes next.
4. Tick the same tools on both blocks.

The user message is added when a turn starts, not when the run comes back from the tools. The output key gets the final
answer. Tool-node tools may read the state. A Tool node has *ask first* and a tool-call limit per turn, but no timeout.

**Expand into a loop** on an AI agent draws it this way for you, with a Merge before a Conditional that follows. It refuses, and says why, when a setting has no place in
a loop: handoffs, sub-agents, structured answers, extra context keys, continuing its conversation, or clearing old tool
results. Handoffs and sub-agents exist on AI agents only.

Imported code that uses `ToolNode` opens as these blocks. In mock runs the model calls one tool once per turn.

## Conditional: choosing a path

You name and order the branches; the last is the default. A branch may have several destinations: hold **Shift** while
dropping a connection on its port to add one. The chosen branch then runs them all in parallel. A plain drop re-routes
the branch. In exported code this is a `lambda` over the router that lists the `path_map` keys as `branch:node`; Graphelier reads it
back on import.

A branch cannot lead straight to another Conditional, because LangGraph routes between nodes and a router is not one.
Graphelier reports it; put a **Merge** between the two.

### By rules

Write Python conditions over `state.key`, or `state.get("key", default)` for a key that may not be set.

- `status(state.test_report) == "pass"` matches the report's `STATUS:` (or `VERDICT:`) line exactly, with no model call.
  Prefer it to an LLM router when the agent is told to start its answer with such a line.
- `state.remaining_steps < 3` lets a loop end itself before LangGraph's recursion limit. Graphelier declares the managed
  `RemainingSteps` value for you.

### By asking a model

A model reads each branch's description and picks one.

- **Which branch is taken:** the one whose name is the reply or its first line (markdown and quotes ignored), or the only
  branch name that appears in it as a whole word. A reply that names none or several takes the last branch and logs a line
  naming the reply.
- **How to answer** replaces the closing line `Answer with exactly one of: {routes}`.
- **Answer through a tool** makes the model choose with a tool call whose `route` must be a branch name, plus a one-line
  reason (LangChain `with_structured_output`). The model must support tool calling.
- **Temperature** is the router's own, else the router-wide default in the environment, else the provider's default. Use `0` for more
  repeatable choices.
- **Choose several branches** runs all the chosen ones.
- **Hand out tasks:** name a state key and the model gives each branch it picks one or more tasks. The branch's nodes run
  once per task (`Send`) and read it there.

### Once for each item of a list

This is map-reduce with LangGraph's `Send`. Name the list's state key and the key each run gets its item under.

- The first branch's nodes run once per item, all at the same time. The second branch is taken when the list is empty.
- Each run gets the whole state plus its item. *What each run receives* can replace that with a Python dict built from
  `item` and `state.<key>`; only state keys reach the node.
- Give the key the workers write a reducer, such as "list (each node appends)", so every result is kept. Validation
  names a key that has none.

## Letting a step pick the next node

- **Update state:** tick *Pick the next node here*, add branches with conditions and connect each output
  (LangGraph `Command(update=…, goto=…)`). Conditions are checked on the state before the update; the last is the default.
- **Tool** (a Python step): tick *The code picks the next node* and return `Command(update=…, goto=…)`, or
  `goto=[Send(…)]` to run a node several times. Connect every node it may name.

## Subgraph

A Subgraph runs another Graphelier project folder, or a single `.graphelier.json` file, as one step.

- **Choosing it:** *Choose folder…* or *Choose file…*. The path is relative to this workflow's folder. Double-click the
  block, or use *Open in a tab*, to edit it.
- **Passing data:** *Passed in* fills the subgraph's keys and *Taken back* copies its results. With no rows, every key
  both workflows have goes both ways. The subgraph starts from its own initial values and shares the run's checkpointer.
- **Running:** the run log shows each of its steps. The folder is loaded when the run starts. A missing folder, or a
  subgraph that leads back to this workflow, is refused.
- **Shipping:** exported Python embeds the subgraph, so the file stays standalone. A project folder does not: ship the
  subgraph's folder with it. `requirements.txt` starts from Graphelier's default list and adds what subgraphs need. An
  existing file keeps your lines; packages from that list that it does not name are added.

## Reliability settings (any block)

Open *Reliability & debugging* in the inspector. Unset values mean LangGraph's own defaults. These are set per node, not
through variables, because they describe the graph and not the place it runs in.

| Setting | What it does |
| --- | --- |
| Retry attempts | Also the first wait, backoff, longest wait, exact waits (no jitter), and which exceptions are retried (`ValueError`, `httpx.HTTPError`; empty = LangGraph's default). |
| Cache results for the same input | Kept for N seconds (*No expiry* unless set). In memory, unless `CACHE_URL` names SQLite or Redis; runs started in Graphelier always use memory. A durable cache is kept per workflow, and any edit of the workflow starts it afresh. It does not notice other changes, such as another model in `LLM_MODEL` or an edited file that the node reads: old results then stay until they expire. |
| Run last | The node waits for every other branch (`defer=True`). |
| Timeout (s) | A slower call fails with `TimeoutError`, which retries and *On failure go to* handle like any error. Not for Human input or Tool node. |
| Async code | For Python steps: the step is an `async def` and may `await`. `app.invoke()` keeps working on exported modules. |
| On failure go to | After its retries, the error is written as `node: ErrorType: message` into a state key (`error` by default) and the run continues at the chosen node or End. The node's own edges are skipped. |
| Pause before / after | Breakpoints, in Graphelier only. |

**About timeouts.** Async code is cancelled. Synchronous code, such as an agent or a plain Python step, cannot be
stopped: Graphelier stops waiting and the call finishes in the background, its result unused. It never keeps the process alive
at exit. The timeout is Graphelier's own (`_bounded`), because LangGraph's `TimeoutPolicy` works only when a whole graph runs
with `ainvoke` / `astream`.

## Name and version

**State & tools → Workflow** holds the workflow's name, workspace, version and description. The version is optional and yours to
choose, such as `1.2.0`. It is saved with the workflow and shown beside its name on the canvas; without one, nothing is
shown.

## Workflow state

The **State & tools** tab has a list of its pages at the left: the state schema, tools, MCP servers, the workflow's own
settings (checkpointer and recursion limit among them), shared instructions, variables, observability and a live preview
of the generated Python. It opens on the state schema.

Each field has a type and, where needed, a reducer that says how repeated writes combine: chat messages, lists each node
appends to, dicts that merge, or numbers that add up. Any `Annotated[type, reducer]` works. Nodes that run in parallel
and write the same key need a reducer; validation names those that lack one.

### Parallel limit

*Parallel limit* on the *Workflow* page caps how many tasks of a run work at the same time: parallel branches and the
copies a fan-out starts. It is LangGraph's `max_concurrency`. Use it to stay under a provider's rate limit. Unset means
`GRAPHLR_MAX_CONCURRENCY`, and no limit without that. Runs, the project's own runner and exported code all use it.

LangGraph counts some waiting against the limit, so:

- A limit of 1 turns off live text and the events your nodes publish, in runs started in Graphelier and with the
  project's runner.
- A run may work on one task less than the limit until the first output arrives.
- A Functional API workflow runs without the limit: its tasks wait for each other and would never finish.
- If code of your own calls `@task` functions inside a node and waits for them, give the limit room for the waiting
  nodes too, or the run stops moving.

## Models and providers

Any model field accepts `provider:model`, `$NAME`, or `$NAME|fallback`.

Agents and LLM routers with an empty model field use the workflow's **Default model** (State & tools → Workflow). It
starts as `$LLM_MODEL|anthropic:claude-sonnet-5-5`: read `LLM_MODEL`, else use Claude Sonnet. To switch every agent at
once, set `LLM_MODEL=<provider>:<model>` and the provider's key (such as `OPENAI_API_KEY`), plus `OPENAI_BASE_URL` for an OpenAI-compatible server.

Before a real run Graphelier lists keys that look missing for the providers in use.

## Shared instructions

**State & tools → Shared instructions** adds the same text after the system prompt of every AI agent and Model node.
Each node can switch it off.

- It can be a file in the project folder, such as `AGENTS.md`, typed text, or both. `LLM_SHARED_PROMPT_FILE` can name the
  file instead (see the [reference](../reference/environment.md#models-and-agents)).
- The file is read when the workflow runs, relative to the project folder. By default that is the workflow's folder,
  and runs outside Graphelier use the current folder. The [environment reference](../reference/environment.md#graphelier-and-its-runner)
  says how to change it.
- A missing file stops the run.

## Keyboard shortcuts

The shortcuts for the canvas, the tabs and the run viewer are in [Keyboard shortcuts](../reference/keyboard-shortcuts.md).

## Example: the dev pipeline

The Dev pipeline example (in the repository's `workflows/` folder) is a preflight → developer → tester → reviewer → finalizer workflow.
Its agents use the [code graph tools](tools.md#code-graph-tools), so install the `codegraph` command first.
Its agents read the `AGENTS.md` beside it as their [shared instructions](#shared-instructions). To have the pipeline work
on your own project, set `GRAPHLR_PROJECT_DIR` to that folder; the `AGENTS.md` there is then the one read, and a run
stops if it has none.

- Preflight sends invalid requests straight to the finalizer.
- The tester sends work back only for a failure or a fix the source needs. `STATUS: pass_needs_seam` (tests pass, but some
  behaviour can't be reached by a test) goes on to the reviewer, who decides whether that gap must be closed.
- The reviewer can send work back to the developer.
- When a change relies on something outside the repository (an operating system, framework, library, database, browser,
  device or service), the developer tries it in a small experiment and reports it under `OUTSIDE BEHAVIOUR` as `CHECKED` or
  `NOT CHECKED`. The tester runs a missing experiment itself, and the reviewer sends the change back when the proof is
  missing and could be had. What can't be tried on this computer is listed in the final verdict.
  Each experiment needs a control: the same call in a case that must give the new answer. Without one that passed, the
  experiment proves nothing.
- When a test run fails, the developer and the tester find the failing test's name before they run or edit anything else. A
  later clean run doesn't cancel the failure: it is explained or reported by name.
- Neither loop runs on until the step limit: the tester and the reviewer can each send work back three times. A loop that is
  still not done then goes to the finalizer with a note, and the final verdict lists what is still open.

Each agent's prompt names its tools and what to use them for: `code_explore` to find code; `read_file`, `grep` and
`git_diff` to read; `edit_file` and `write_file` to change files; `run_shell` only for builds, tests and `git status`.
Keep the prompt in step when you change an agent's tools, because models otherwise fall back on shell commands.
