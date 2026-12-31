# Feature reference (source for user documentation)

The raw material for Graphelier's user documentation: one entry per feature, written from the user's side. `docs/guide/`
and `docs/reference/` are the current user guides and `docs/agents/` explains the code; this file collects what a documentation
writer needs for each feature.

Each entry has: **What it is for**, **How to use**, **Settings** (node setting, then environment variable, then the
default), **Limits**, and **Verified** (what has been tried, so the docs do not promise more).

Add or update an entry when a user-visible feature changes.

**Two kinds of entry.** *Part 1* (newest features) records what was verified. *Part 2* (everything else) is condensed
from an earlier `README.md`; its features have not been re-tried one by one, so check behaviour in the app before writing
step-by-step instructions from it.

# Part 1: newest features

---

## Light, dark and automatic appearance

**What it is for.** Working in a dark or a light window, or matching the rest of the computer.

**How to use.** Settings (the **Settings** button, or `Ctrl/Cmd+,`) > **Appearance** > *Theme*: *Auto*, *Light* or *Dark*. It applies at once to every screen, the
Run viewer included, and to the app icon (window, macOS Dock, the logo at the top left), which has a light and a dark version. Pointing at the logo shows the name and version.
*Auto* follows the system's setting and changes with it while Graphelier is open. The same page has
*Tint*: *Violet* (the standard), *Cream* (warm paper, blue accent), *Apricot* (orange), *Ocean* (blue), *Rose* or *Graphite* (grey). It
colours the whole interface and the Run viewer, in light and dark; the app icon stays the same. Below it is
*Text size*: *Small*, *Medium* or *Large* (the standard). It scales the whole interface and is remembered.

**Settings.** Kept in the settings file on this computer (not in workflows). Defaults: *Auto*, *Violet* and *Large*. *Reset all settings*
returns to them. There is no environment variable.

**Limits.** *Auto* shows light if the system does not report a theme. System file dialogs follow the system, not this
choice. The icon in Finder, and the Dock icon while Graphelier is closed, is always the dark one; so is the macOS app
switcher's (Cmd+Tab). Linux on Wayland and the Windows `.exe` file show no Graphelier icon yet.

**Verified.** Tests cover saving, the switch from a simulated system theme, both appearances and the text contrast of every tint. Screens were checked
in images rendered without a window, and the dark graph screen in the running app on macOS. Not tried: switching the
real system appearance, Windows, Linux.
The app icon showed in both appearances in the macOS app, and followed a change while it ran (checked by hand).


## Fonts and text rendering

**What it is for.** Reading more comfortably: a familiar font, heavier or lighter letters.

**How to use.** Settings > **Appearance**. *Interface font*: *Inter*, *System font* or *Other font…*, which opens a list to search.
*Code font*: *IBM Plex Mono* or an installed font with fixed width. *Text weight*: *Lighter*, *Standard*, *Stronger*. *Letter spacing*:
*Even* or *Crisp*. Each choice applies at once; *Preview* shows a sample. *Reset fonts and text* is always drawn in Inter.

**Settings.** Kept in the settings file on this computer (not in workflows). There is no environment variable.

**Limits.** Fonts without the basic letters, symbol fonts and damaged files are not offered or not used. A missing font is
replaced by the standard one until it is back. Text is always
smoothed, in grey only: there is no way to switch that off or to use coloured (ClearType) smoothing.

**Verified.** Tests cover saving, searching, choosing, a missing and a damaged font. Layout tests ran with seven interface and two code
fonts on macOS. Not tried: Windows, Linux.


## Agent loop drawn as blocks (Model and Tool node)

**What it is for.** The loop inside an *AI agent* (model asks for tools, tools run, model reads the results) drawn on
the canvas, so each step can be seen and edited. The tool requests and results are kept in the shared conversation
history.

**How to use.**
1. Add **Start → Model → Conditional**.
2. On the Conditional, give one branch the rule `state.messages[-1].tool_calls` and connect it to a **Tool node**.
3. Connect the Tool node back to the Model, and the default branch to whatever comes next.
4. Tick the same tools on the Model and on the Tool node.

*Model* settings: tools, model, temperature, reasoning, guardrails, system prompt, user message, the state key for the
final answer, history size, summarising, fallback models and model calls per turn. The user message is added when a turn starts, not when the run comes back from the tools.
*Tool node* settings: the tools it can run (MCP servers included), *ask first* per tool, and tool calls per turn. Its
tools may read the workflow state.

**Expanding an agent.** *Expand into a loop* in an AI agent's inspector turns it into these blocks, keeping its
settings and connections (Undo brings the agent back). If a Conditional follows, a Merge is put before it. It refuses, naming the reason, for an agent with handoffs,
sub-agents, structured answer fields, extra context keys, a continued conversation, clearing of old tool results, no
tools, or imported code.

**Choosing between this and AI agent.** AI agent is shorter and has more options. Use the drawn loop when you need to
see or change the steps between the model and its tools.

**Limits.**
* AI agent only: clearing old tool results, handoffs, sub-agents, structured answer fields, context from earlier steps.
* The loop keeps the conversation in the shared history, so an expanded agent's later steps see its tool calls too.
* A Tool node has no timeout.
* In **Mock** runs the model calls one tool once per turn.

**Import.** Code that uses `ToolNode(...)`, with a model-calling node that branches to it and is called back, opens as
these two blocks.

**Verified.** Exported code and the runner on real LangGraph with a fake model: history is user message, tool request,
tool result, answer. The new blocks have not been looked at in the running app.

## Guardrails: personal data and blocked text

**What it is for.** Keep personal data away from the model and stop a run on forbidden text.

**How to use.** On an AI agent or Model block open **Guardrails**, tick the kinds of data, choose what to do, and
optionally give a regular expression that stops the run.

**Settings.**

| What | Variable | Unset |
| --- | --- | --- |
| Kinds: `email`, `credit_card`, `ip`, `mac_address`, `url` (comma separated) | `LLM_PII_TYPES` | off |
| Action: `redact`, `mask`, `hash`, `block` | `LLM_PII_STRATEGY` | redact |
| Regular expression that stops the run | `LLM_BLOCK_PATTERN` | off |

**What is covered.** Everything the model is given or answers with, the arguments of the tools it asks for, structured
answer fields, and the prompts and replies the node adds to the message history. The ticked kinds are also removed
(always as `[REDACTED_…]`) from the run log, saved runs, the CI runner's output and result file, and Langfuse traces;
text then appears once it is complete, not as it is written. LLM routers follow the variables (they have no inspector
section of their own).

**Limits.** State keys keep the text a run was given, so tools and code nodes still see it. A saved run keeps what you
type in the Run tab with that data removed, and leaves out your replies to a paused run; on screen both stay as you
typed them. LangSmith traces from the project's runner or exported code, and what your own code prints, are not
cleaned. No other middleware can be added.

**Verified.** Tested on real LangGraph in the exported code and the runner. The inspector controls have not been
checked in the running app, and Langfuse redaction has not been checked against a Langfuse server.

## Limiting the conversation history

**What it is for.** Stop `state.messages` from growing without end.

**How to use.** On an AI agent turn on *Keep conversation history* and set *keeping at most N messages*. On a Model
block set *History keeps at most*. On either, *History token limit* caps the size in tokens instead, or as well; the
tokens are counted approximately, and the latest message is always kept.

**Settings.** Node value, else `LLM_HISTORY_MESSAGES` / `LLM_HISTORY_TOKENS`; unset keeps everything.

**Limits.** Older messages are removed (to summarise instead, see *Summarise after* on an AI agent). Nodes that write
the history side by side (parallel branches, or once per item) each remove the old messages one by one, so the history
can pass the limit by what the others added until the next node trims it. They never trim in code imported from Python,
with a `messages` field of another type, or beside a subgraph that writes the history: a number set there is reported
as a problem. Summarising is still not offered beside another writer.

## Ending a loop before the step limit

**What it is for.** Leave a loop cleanly instead of failing at LangGraph's recursion limit.

**How to use.** Add a branch rule such as `state.remaining_steps < 3`. Graphelier declares the value itself; it is not a
run input and no step may write it. The limit is *Recursion limit* on the State & tools tab.

## Checkpoints that survive a restart

**What it is for.** Stop a run for human input and finish it later, from another process.

**How to use.** Set `CHECKPOINT_URL` (Add variable → *Durable checkpoints*) to `sqlite:PATH` (or a path ending in
`.db`) or a `postgresql://` address. The run prints its thread id. To continue:

```bash
python runner/graphelier_run.py run graphelier.workflow.json --thread-id ID --resume --human file:answers.json
```

The exported module reads the same variable and takes the thread id as its second argument.

**Packages.** A project's `requirements.txt` lists the SQLite one. An exported `.py` needs it installed by hand.
Postgres needs `langgraph-checkpoint-postgres` and `psycopg[binary]`.

**Limits.** Runs started inside Graphelier never write checkpoints to disk. The address is treated as a secret.

**Verified.** SQLite: yes. Postgres: yes, against PostgreSQL 18 (the resume test passes with `GRAPHLR_TEST_POSTGRES_URL` set).

## Tracing

**Langfuse.** Set `LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` (and `LANGFUSE_BASE_URL`, or the older `LANGFUSE_HOST`, if self-hosted; the Run viewer's Langfuse source needs one of them, Langfuse Cloud included) and install
`langfuse`. Runs from Graphelier and from a project's runner are traced. An exported `.py` traces only when the workflow
declares `LANGFUSE_PUBLIC_KEY` in Environment and the file is run as a script; code that imports `app` passes its own
callbacks. `GRAPHLR_LANGFUSE=0` turns tracing off.

**Unreachable servers.** When a run starts, Graphelier and a project's runner check that something answers at the Langfuse
address and at the model address in `OPENAI_BASE_URL` or `ANTHROPIC_BASE_URL`. The log names one that doesn't answer. Without Langfuse
the run goes on untraced; for a model address it is only a warning. Addresses reached through a proxy aren't checked.

**LangSmith.** Off in runs started in Graphelier, because it would receive prompts and tool data without secrets
removed. The project's own runner and exported code trace with `LANGSMITH_TRACING=true` and `LANGSMITH_API_KEY`.

## Serving with LangGraph Server

**How to use.** *Export → Add langgraph.json*, then in the project folder:

```bash
pip install -U "langgraph-cli[inmem]"
```

Copy `.env.example` to `.env`, then:

```bash
langgraph dev
```

Needs Python 3.11 or newer (the file asks for 3.12). The server brings its own persistence.

**Verified.** `langgraph dev` serves the graph. `langgraph build` makes an image that loads the graph (LangGraph CLI 0.5.2).
Starting the image needs a LangGraph license key; no authentication is configured, so keep the server to your own computer
or add it first.

## Importing graphs with `compile()` options and builder loops

**What it is for.** Show more of an existing LangGraph file as it really runs.

**What is read.**
* `for name in [...]:` loops over a literal list that add nodes or edges.
* `interrupt_before` / `interrupt_after` given as literal node names or `"*"`: shown as breakpoints.
* `checkpointer=InMemorySaver()` or `MemorySaver()`: turns the checkpointer setting on.

Other `compile()` options stay in the source and the import warns about them. Graphelier does not rewrite an imported
file's `compile()` call, so **changing a breakpoint on an imported graph makes Export refuse**, with a message.

## Unsaved work

Closing a tab or the window with unsaved changes asks first, `Cmd+Q` included. Quitting from the macOS Dock does not
ask. Exporting does not count as saving.

## Recently opened workflows

**Open** is a drop-down: **File…**, **Folder…**, then up to 10 recently opened workflows, each listed by name under a folder
icon when the entry is a project folder and a file icon when it is a single file. Hover one to see where it is.

When that list has nothing to open (the first start, or every entry forgotten, moved or deleted), it holds two example
workflows to learn the editor with: **Dev pipeline** and **WeatherHelper**. They are editable copies in the `examples`
folder beside the settings file; your changes to them are never written over.

# Part 2: the rest of Graphelier

## Workflows and tabs

**For.** Working on several workflows at once.
**Use.** `Ctrl/Cmd+N` or **+** opens the New dialog (name and folder, or **Choose a folder later**). **Open** puts a file or
project folder in a new tab, or switches to it if it is open. `Ctrl/Cmd+W` or **×** closes; `Ctrl+Tab` /
`Ctrl+Shift+Tab` cycle. The window's title names the workflow in front. Graph, selection, zoom, unsaved state and run are per tab; a run continues while you work
elsewhere. An example, `workflows/dev_pipeline.relay.json`, shows a preflight, developer, tester, reviewer and finalizer
loop.

**Window.** The top row has a tab for each open workflow, then **New**, **Open**, **Save**, **Export** and **Settings**
(icons only on a narrow window). The second row has the views of the workflow in front (**Graph**, **State & tools**,
**Run**, **Run viewer**) and the run controls. Two workflows of the same name also show where each is kept.

**Keyboard and screen readers.** `Tab` walks the window from the top and a ring shows which control has the keyboard;
`Return` or Space presses it. Controls have names for screen readers. **Limits.** Nodes, lines and the minimap are not
reached by every keyboard action, and it was not tried with VoiceOver.

**Version.** *State & tools > Workflow > Version* gives the workflow a version of your choice (`1.2.0`), saved with it and
shown beside its name on the canvas; empty shows nothing. Graphelier does not raise it for you, and runs and exported code do not use it.

**App version.** *Settings > General* shows the version of Graphelier itself, from the release it was built from, and `graphlr --version` prints it. It is separate from a workflow's version.

**Updates.** Once a day Graphelier asks GitHub for its newest release. A newer one shows in the status bar and in *Settings >
General > Updates*, where *Check now* asks at once. In the installed macOS app, *Update to …* downloads the installer, compares its
checksum with the release's and opens it; elsewhere *Open the release page* leads to the files. Nothing is downloaded without a
click. The daily check is on by default; the switch below the buttons or `GRAPHLR_UPDATE_CHECK=0` turns it off. **Limits.** Betas
are not offered. The installer is not signed, so the checksum finds a damaged download but not a false release. When the
installer is done, Graphelier restarts by itself with the same saved workflows open; with unsaved changes or a run in progress it
waits for *Restart now*. Workflows that were never saved are not reopened. The update from 0.1.1 to 0.1.2 was done with the button; the restart
was tried with a stand-in for the installer.

## Canvas, node library and inspector

**For.** Drawing the graph.
**First screen.** A new, untouched workflow shows a card between Start and End: drag an AI agent there, *Open an
example*, or *Open a .py file*. Its problems are reported from the first edit on.
**Use.** Drag a card from the library (Graph tab; `/` searches) or click it. The library list scrolls when the window is short. Drag from an output port to an input port
to connect (the Connect tool drags from anywhere on a node). Click an edge to choose *as soon as the source finishes*
or *after all joined sources finish*. Pan by dragging the background or with the Pan tool; zoom with Ctrl+scroll,
pinch or the zoom box; fit-to-view; snap to grid; a minimap while part of the graph is out of sight (not on a narrow
canvas). `Delete` removes the selection; undo and redo.
*Auto-layout* (top right) arranges every node; the button next to it switches between *Top to bottom* and *Left to
right* and arranges again. The direction is saved with the workflow and changes nothing in the code.
Shift- or Cmd/Ctrl-click adds a node to the selection and Shift+drag on the background selects a box; selected nodes
move and are deleted together. Copy, cut, paste and duplicate keep the connections between the copied nodes and bring
the tools and MCP servers their agents use into the other tab. Find a node by name or function name (Enter for the next
match). Drag a document tab to reorder it. The
inspector holds each block's settings, name, connections, last output and notes. A number that is not set reads
*Default* (*Off*, *No limit* or *No expiry* where that is what it means) and names the variable that then applies.
*Expand* opens a system prompt, user message, question, routing instruction or Python step in a large window; *Done* or
`Esc` closes it, and what was typed is already in the node. Drag the edge of the library or the
inspector to resize it (double-click the edge for the usual width); the button in its corner hides it and a button
(top left of the canvas) shows it again. Both choices are remembered.
**Problems.** The status bar counts them (unconnected outputs, unreachable nodes, bad or duplicate names, missing model
or output key, unknown tools, a missing shared instructions file). Click the count to list them, and click one to go to
its node or its page of *State & tools*. A node with a problem carries a warning triangle; point at it to read why.
Notices appear at the top right of the canvas.
**Shortcuts.** `Ctrl/Cmd+,` Settings, `N` new tab, `W` close, `O` open, `S` save (`Shift+S` save as), `Enter` run,
`Z` undo (`Shift+Z` or `Ctrl+Y` redo); `C` copy, `X` cut, `V` paste, `D` duplicate, `A` select all, `F` find node; `V` select, `H` pan, `C` connect, `A` add node, `/` search, `Del` delete.
**Tracing lines.** Point at a block, or select it: its lines (also handoff and *asks* lines) are highlighted and the
others fade. *Auto-layout* keeps a router's branches in the order of its ports and puts an agent reached only by a
handoff below the agent that hands off.

**Direction.** Every line ends in an arrowhead at the block it goes to, also handoff lines. An *asks* line ends in a
dot at the agent that is asked.

**Long names.** A name or function name too long for its card ends in an ellipsis; point at the block to read it in
full.

**Zoomed out.** Below 60% a block shows its icon and name only, in text that stays readable. A name that does not fit
beside the icon takes its room, and a bar in the icon's colour stands at the card's edge.

**Auto-layout.** Keeps room for edges that skip levels or loop back, and arranges the blocks so that lines cross and
turn as little as it can find. It moves every block, so blocks you placed by hand are rearranged.

When the graph would fit at least 15% larger flowing the other way, *Auto-layout* suggests it (*Try left to right*);
nothing changes until you click it.

**Arrange selection.** With two or more blocks selected, the *Auto-layout* button reads *Arrange selection*. It lays
those blocks out by the connections between them, about where they were, and leaves every other block and the view
alone. Where the result would cover another block, it goes to the nearest clear place. Undo puts it back. Click the
background to clear the selection and arrange everything again.

**Align to grid.** Puts the middle of every block on the 16 px grid and keeps the arrangement and the view; with two or
more blocks selected, only those move. Lines that were nearly straight become straight, and no block is put on top of
another. Undo puts them back. The button is greyed out when there is nothing to move, and reads *Align* on a narrow
canvas. *Auto-layout* and *Arrange selection* always end on the grid. Lines run on the grid or halfway between its dots;
*asks* and handoff lines are slanted and do not. *Snap on / off* in the status bar says whether blocks you drag, add or
paste land on the grid; Graphelier remembers it.

A straight run of more than 8 blocks is folded into columns (rows, left to right) of at most 8. A run with a loop or
a skipping edge beside it is not folded.

**Back to X.** A line that returns to a block four or more steps back is shown as a *back to X* tag where it leaves.
Point at the tag or a block to see the line; click the tag to select it.

**Lines.** Edges go round the blocks in their way, also after you drag a block, and unrelated edges do not lie on top
of each other where there is room.

**Limits.** Start, End and nodes of an imported file cannot be copied. Edges are routed automatically (no waypoints).
Handoff and *asks* lines are straight and can pass behind a block.

## Block types

| Block | What it does |
| --- | --- |
| Start / End | where the run begins and ends |
| AI agent | a model with tools and its own loop |
| Model / Tool node | the same loop drawn out (Part 1) |
| Tool | a Python step |
| Update state | sets state keys; can pick the next node itself |
| Human input | pauses and asks a question; the reply goes into a state key |
| Conditional | branches, by Python rules or by a model |
| Merge | joins paths |
| Subgraph | runs another Graphelier project folder as one step |

## Shared instructions

**State & tools > Shared instructions** gives every AI agent (sub-agents included) and Model node the same standing
rules: the node's own system prompt comes first, then the text of a **File** in the project folder (for example
`AGENTS.md`), then the **Text** typed there, in one system message.

* Untick *Use shared instructions* on a node to leave it out. LLM routers never get them. A subgraph uses its own
  workflow's setting.
* `{state.key}` is not replaced in the file or the text.
* The file is read at the first model call of a run, not by the editor. It must be inside the project folder and must
  not be a secrets file. Missing or refused, the run stops with an error naming it.
* The path starts at `GRAPHLR_PROJECT_DIR` (Environment, else the shell). Unset, runs from Graphelier use the saved
  workflow's folder and runs outside it the current folder. **State & tools** says where it looked. `LLM_SHARED_PROMPT_FILE` names a file
  for workflows that set none.
* Do not use a file you do not trust: models follow what it says, and the text appears in the run log.
* A project saved by this version needs runner version 43 or later (**Export > Save and update runner**).

## AI agent

**Basics.** Model (`provider:model`), system prompt, user message with `{state.key}` placeholders, temperature, tools,
conversation history, output key.
**Options.**
* *Context from earlier steps*: ticked outputs are added under the message as labelled sections; empty ones left out.
* *Answer with fields*: a structured answer (text, numbers, yes/no, lists, a fixed choice, nested objects and lists of
  objects; any field can be optional); the output key holds a dict.
* *Continue its own conversation when a loop comes back*: kept in `state.<ident>_conversation`.
* *Sub-agents* (*Agents it may ask*): one `ask_<agent>(task)` tool each. The asked agent starts empty, returns only its
  answer, writes nothing to state. Give it a *When to ask it* text. No cycles, no handoffs or "ask first" inside it.
* *Agent handoffs* (*Can hand off to*): `transfer_to_<node>(task)` ends the agent and the run continues at that node.
* *Ask first* (per tool or MCP server): each call waits for approval. Use the **Approve** / **Reject** buttons (several
  calls are answered one by one), or reply `approve`/`yes`, `{"args": {...}}`, or a reason to reject.
  In the runner, `--human file:answers.json` answers; otherwise exit code 3; `--human default` rejects.

**Settings** (node value wins, then the variable, then off or the provider's default):

| Option | Variable |
| --- | --- |
| Model calls / tool calls per run (an agent is told when few model calls are left) | `LLM_MAX_MODEL_CALLS` / `LLM_MAX_TOOL_CALLS` |
| Model calls in a row that only read or search, before the agent is told to test an idea or answer (no node setting) | `LLM_MAX_LOOKUPS` |
| Answer tokens, top_p, seed | `LLM_MAX_TOKENS`, `LLM_TOP_P`, `LLM_SEED` |
| Tool choice, parallel tool calls | `LLM_TOOL_CHOICE`, `LLM_PARALLEL_TOOL_CALLS` |
| Provider arguments (a JSON object) | `LLM_MODEL_ARGS` |
| Request timeout, retries (a call that fails mid-answer is retried too) | `LLM_TIMEOUT`, `LLM_MAX_RETRIES` |
| Reasoning effort (`none` to `max`, provider dependent) | `LLM_REASONING_EFFORT` |
| Fallback models (tried when a call fails) | `LLM_FALLBACK_MODELS` |
| Summarise after N tokens (what the model was sent, not counting cleared tool results), keep last M messages | `LLM_SUMMARIZE_AFTER`, `LLM_SUMMARIZE_KEEP` |
| Keep last tool results, clear after | `LLM_KEEP_TOOL_RESULTS`, `LLM_CLEAR_AFTER` (`LLM_CLEAR_TOOL_INPUTS=1` also empties call arguments) |

## Models and providers

The workflow's **Default model** (State & tools → Workflow) is used by every agent and LLM router with an empty model
field. It starts as `$LLM_MODEL|anthropic:claude-sonnet-5-5`. A model field takes `provider:model`, `$NAME` or
`$NAME|fallback`. Set `LLM_MODEL` (with the provider's key and, for a compatible server, base URL) to switch every
agent. Before a real run Graphelier lists keys that look missing. *Use Responses API* (Run options, Live runs) switches OpenAI
and Azure OpenAI models made with `init_chat_model`.

## Conditional routing

Branches are named and ordered; the last is the default. A branch may have several targets (hold **Shift** while
dropping on its port), which run in parallel.
* **Rules:** Python over `state.key`. `status(state.report) == "pass"` matches a `STATUS:` or `VERDICT:` line.
* **LLM router:** a model reads the branch descriptions. Temperature from the node, else `LLM_ROUTER_TEMPERATURE`.
  *How to answer* replaces the closing instruction; *Answer through a tool* forces a valid branch name. A reply naming
  no branch or several takes the last one and logs a line.
  *May choose several branches* runs them in parallel; naming a *task* state key has the model give each chosen branch
  one or more tasks, and its nodes run once per task.
* **Once for each item of a list** (map-reduce): the first branch runs once per item in parallel; the second is taken
  for an empty list. Keys the workers write need a reducer. Each run receives the state plus its item, or the dict you
  write under *What each run receives* (from `item` and `state.<key>`).
* **Code that picks the way:** an Update state block with branches, or a **Tool node** with *The code picks the next
  node* (return `Command(goto=…)`, or `goto=[Send(…)]`). Such lines, and agent handoffs, are dashed and labelled.

## Update state, Human input, Subgraph

**Update state** can *Pick the next node here*: conditions are checked on the state before the update.
**Human input** pauses the run and asks in the Run tab (checkpointer required, set up for you).
**Subgraph:** *Choose folder…* or *Choose file…* (a project folder or one `.graphelier.json`, relative to this workflow);
double-click the block to open it. The run log shows its steps. *Passed in* / *Taken back* map keys; with
no rows, shared keys go both ways. Exported Python embeds it; the runner loads the folder at run start. Ship the folder
with the project. `requirements.txt` starts from Graphelier's default list and adds what subgraphs need. An existing file keeps your lines; packages from that list that it does not name are added.

## Reliability and debugging (any block)

Retries (first wait, backoff, longest wait, exact waits, which exceptions); cache results for the same input (in
memory, or SQLite / Redis through `CACHE_URL` outside Graphelier's own runs; a durable cache is kept per workflow and
starts afresh after an edit); **Run last**; **Timeout (s)** (not Human input or Tool node; synchronous code is abandoned, not stopped);
**Async code** for Python steps; **On failure go to** another node, with `node: ErrorType: message` in a state key;
pause before / after. Unset means LangGraph's defaults. These are per node, not environment variables.

## State and tools

A list at the left chooses the page: *State schema* (where the tab opens), *Tools*, *MCP servers*, *Workflow*, *Shared
instructions*, *Variables*, *Observability*, *Generated Python*.
**State:** fields with types and reducers (chat messages, append lists, merging dicts, adding numbers). Nodes running in
parallel that write one key need a reducer. **Checkpointer**, **recursion limit** and **parallel limit** are set here;
the tab previews the generated Python.
**Python colours:** keywords, text, numbers, comments and the names after `def` and `class` are coloured in a Python step
(also in its *Expand* window), tool bodies, the classes for parameters and the *Generated Python* preview.
**Parallel limit** caps how many branches or fan-out copies work at the same time, for example to stay under a provider's
rate limit (`GRAPHLR_MAX_CONCURRENCY` when the workflow sets none). A limit of 1 turns off live text in runs; a Functional
API workflow ignores the limit.
**Tools:** `@tool` functions with one row per parameter (name, type, default). Options: parameter descriptions; *reads
the workflow state*; *writes state keys* (`_write_state("key", value)` in the body); *returns (content, artifact)*;
classes (Pydantic, enums) for the parameters; *return errors to the model*; *async body*.
**Fetch URL** preset reads http and https only: `file:`, `ftp:`, `data:` URLs and
link-local (cloud metadata) addresses are refused, redirects included. A workflow that still has an older copy of the
preset is flagged in the notes card when opened: remove the tool and add it again. So is an older copy of the removed
**Calculator** preset, which had no limit on number size.
**Ready-made** (*+ Add tool…*): List directory, Read file, Search files, Git diff, Edit file, Write file (inside the
project folder, secrets and `.git` refused; Read file takes several files or line ranges in one call with `ranges`; Git diff continues a cut-off answer from `start_line`, so a large change can be read whole, and leaves out a file with more than `GRAPHLR_GIT_DIFF_LINES` changed
lines and names it); **Run shell** (a policy that refuses network, privileged and destructive commands, `.git` paths,
a recursive search that would read `.git` or secrets files,
`ps eww` / `ps auxe` / `ps -E` and `/proc/*/environ`; `GRAPHLR_SHELL_*` variables tune it; a command repeated with no file changed is not run again, also when only the names of its temporary files differ; a guard rail, not a sandbox;
committed secrets still show in git history); **Code graph** tools (need `codegraph`;
a missing index is built on first use, kept out of git).
**Read folders:** `GRAPHLR_READ_ROOTS` (absolute or `~` paths, separated like `PATH`) lets Read file and Search files also
read folders outside the project, such as dependency sources. Unset by default; never writable; secrets stay refused.
**Output budgets** have overridable defaults: `GRAPHLR_READ_FILE_LINES` 300, `GRAPHLR_READ_FILE_MAX_LINES` 400,
`GRAPHLR_READ_FILE_CHARS` 19000, `GRAPHLR_GREP_CHARS` 7700, `GRAPHLR_GIT_DIFF_CHARS` 8000, `GRAPHLR_GIT_DIFF_LINES` 3000,
`GRAPHLR_LIST_DIR_ENTRIES` 300.
Also: `GRAPHLR_LIST_DIR_CHARS` 8000, `GRAPHLR_GREP_HITS` 60, `GRAPHLR_GREP_LINE_CHARS` 200, `GRAPHLR_GREP_TIMEOUT` 30 (seconds),
`GRAPHLR_READ_FILE_LINE_CHARS` 2000, `GRAPHLR_READ_FILE_MAX_BYTES` 20000000, `GRAPHLR_READ_FILE_RANGES` 8, `GRAPHLR_GIT_DIFF_SUMMARY_CHARS` 1500,
`GRAPHLR_FETCH_URL_CHARS` 4000, `GRAPHLR_SHELL_LINE_CHARS` 1500, `GRAPHLR_CODEGRAPH_MAX_FILES` 5.

**Limits of the tools:** a file inside a `secrets/`, `.secrets/` or `.env/` folder counts as a secrets file unless it is
source code. Search files leaves out other git worktrees inside the project (another branch's files), and List directory marks them. Edit file can make several text replacements, in one file or in several, in one call (`edits`); a file gets all of its edits or none, a file that fails does not hold back the others, and the answer says which edits to send again. Edit file refuses a line number whose quoted line also stands nearby until two or three lines are quoted. It also refuses one more edit that changes only the numbers of the same lines, after `GRAPHLR_EDIT_REPEAT` (3, 0 = off) in a row, so an agent cannot loop by renumbering a debug print, also not by removing and re-adding it. Run shell points out a failure that keeps coming back after the agent's edits and tells it to trace the cause (`GRAPHLR_SHELL_SAME_FAILURE`, 4). `GRAPHLR_SHELL_TEST_TIMEOUT` (seconds, unset = off) limits a run of selected tests however long the agent asks for: tests that hang are stopped, with every process they started, and the agent is told to find what they wait for. Dev pipeline sets it to 120, and `GRAPHLR_SHELL_MAX_TIMEOUT` to 300 for every other command.

## MCP servers

State & tools: a `stdio` server (a command, one argument per line) or an `http` server (streamable HTTP URL). Remote
HTTP servers need HTTPS; plain HTTP is allowed for localhost and loopback IPs. An agent enables a server and gets all its
tools, or those under *Only these tools*. Needs `langchain-mcp-adapters`. MCP calls and tool listing time out after 60
seconds by default; set `GRAPHLR_MCP_TIMEOUT` to a positive number of seconds to change this. Secrets stay
out of the project: name the variables a command gets; write `$VAR` in an HTTP header.

Per server: *Keep one session for the run* (servers that keep state), *Let agents read its resources*, *Let agents use
its prompts*. **List tools** starts or contacts the server and lets you tick the tools to keep. No OAuth, no sampling.

## Tool library and tool updates

**Settings > Tool library:** tools kept on this computer, versioned. A workflow gets a **copy** whose card shows whether
it is current, edited or behind (*Update*, *Save to library*, *Revert*, *Show changes*, *Detach*). *Tool source:
Package (graphelier_tools)* imports them from a package (*Build tool package…*). *Workflows* updates outdated copies.
Command line: `graphlr --check-tools PATH...` (exit 1 when outdated), `graphlr --update-tools PATH...`, `--library DIR`.
Graphelier's starter tools are versioned too: untouched copies update on open (unsaved until you save) and a notice at the
bottom of the canvas names what moved and stays until you close it; edited ones are never replaced without a click.

## Team sharing

**Settings > Team sharing:** an MCP library for this computer; **Export** ticked tools and servers to
`graphelier-share.json`; **Import** with a preview (new / same / differs / can't import; *Replace mine*, *Keep both*).
No secret values are written. Tool code and server arguments are exported as written: review them first.

## Environment variables, profiles, settings

**State & tools > Variables:** *This workflow* (saved in the project). Values kept on this computer, such as API keys, are
in **Settings > Profiles**.
The settings file holds keys as plain text: do not share it; `graphlr --show-settings` prints it without secrets.
**Variables this workflow uses:** descriptions, *optional* marks, *Check against profile*, copy `.env.example`,
`requirements.txt` or a CI `env:` block.
**Profiles** (Settings > Profiles): per-setup values (a value, *Same as Default*, *From shell*, *Not set*), Mock or Live,
Python; choose one beside **Mock | Live** in the tab row: the chip is labelled *Runs with* and its tooltip explains what a
profile is and what "n not set" means. A workflow's value overrides the profile, which overrides the environment
Graphelier started from. *Effective environment* and *Import a .env file…* are there too. The file is `~/.graphelier/settings.json` on every system (an older
settings folder is moved there at first start); `GRAPHLR_CONFIG_DIR` moves it.
Secret values never reach project files or exported Python.
**Settings tab** also has: the appearance (theme and text size), Python interpreters (*Detect*, *Verify*), auto-stop limit, defaults for new workflows, and
the files Graphelier keeps.

## Python used for runs

Automatic: a `.venv` or `venv` in the project folder or up to four above, else `python3`; override per tab under
Run > Options. **Graphelier's environment** (Settings > Python) is always `~/.graphelier/venv` (an environment left in `~/.relay/venv` is not used) and installs Graphelier's default package list: review the package list, then
*Create environment and use it* (Python 3.11+). Installing runs package code. Log: `~/.graphelier/venv-install.log`.

## Running a workflow

`Ctrl/Cmd+Enter` or **Run workflow** (becomes **Stop**). A dot on the **Run** tab shows how the run is going: pulsing
yellow (running), amber ring (waiting or paused), green (finished), red (failed), grey (stopped); hover it for the time. **Mock** (default; offline fake model, no key) or **Live**.
Needs `langgraph`, `langchain` and the provider package. Human input and approvals are answered in the Run tab.

## Chat and final answer

**What.** The Run tab's left side takes a request as plain text and shows the workflow's answer, formatted as Markdown, with Python code blocks in colour.
Your messages sit on the right; answers and the workflow's questions on the left.

**How to use.** Type, then **Send** or Enter (Shift+Enter: new line); *Real models* or *Mock model* beside it says what
sending calls. *{ } State* edits the whole input as JSON. *Copy*, under
the answer, takes its source text; a very long answer is opened with *Show all*; *Show log* and *Full state* open the detail; *Clear* empties the transcript (saved runs
stay in History). Human-input questions are answered in the same box. Drag the grip beside the chat to widen it, or press *Focus chat*
to give it the whole tab (the log returns with *Show log*, *Full state*, a second press, or a paused run, which ends *Focus chat*).

**Settings.** One *Chat settings* menu under the box, saved with the workflow. *My message goes into:* the state key
(automatic: a text key no node writes, else `messages`). *Send earlier answers with it:* no, as a conversation in
`messages` (read by agents that keep conversation history and by Model blocks) or as text in a key a prompt names, such
as `{state.history}`; automatic: yes only when the message goes into `messages`. *Show as the answer:* the key shown in
the *Answer* (automatic: the last text a node wrote, else the last AI message). *Clear* forgets earlier messages (*Undo clear* brings them back until the next run).

**Continue.** A saved run opened from History has *Continue*: its conversation is rebuilt in the chat, and the next
message is sent with it if earlier answers are sent (*Chat settings*). Nothing extra is stored for this; only what the
run was sent with can be rebuilt. A continued run offers *Send again*, not *Run again*.

**Again.** *Edit request*, under a message, puts it back in the box, *Send again* repeats the last one, and the Up and
Down arrows walk through what was sent (from an empty box). A failed run shows its first error line, *Show details* and
*Copy error*.

While a run goes, the answering node's reply appears in the chat as it is written; a finished answer is shown from its
start, with your message above it when that is short.

**Limits.** Each message is a new run. Only runs that ended with an answer are remembered, for as long as the app is
open. Live text needs a model that streams (not Mock). It is off while a guardrail names personal data to redact.

## The Run log

The counters above it (model and tool calls, time, tokens, context size) appear once there is a run.

One row per node run (time, model and tool calls, tokens); open it for prompts, replies, tool input and output. Filters,
search, *Follow*, *Copy log*; a *Result* tab with the final state; a figures strip (calls, total run time, tokens, context size); a warning when a node repeats itself
(the same tool call, or one that differs only in numbers or temporary file names and returns the same result) or a call is unusually slow (*Auto-stop on repeats*: 5, 8, 12 or 20). The canvas marks the running, finished and failed
nodes. Replies stream while being written (`GRAPHLR_STREAM_TOKENS=0` turns it off). A Python step can report progress with
`get_stream_writer()`. Secrets are masked in all output.

## Run viewer, history, timeline, compare

**Viewer** (`Ctrl/Cmd+Shift+R`): an overview of one run, with charts of the cache hits and the context size (input tokens) of each
model call; *Open activity* lists every step with details, filters and
search; *Export* saves Markdown. The source can also be a Langfuse trace (long texts cut); its *Profile* list chooses
which profile's address and keys are used (the tab's profile until you pick one; runs are not affected). Works with
Langfuse v4 servers in events-only mode as well as older ones. A spinner shows while runs are being fetched. A pass's
duration leaves out the time it waited for your reply; that wait is shown apart as *Waited for a reply* in its details and
in the activity list.
**History** (beside *Run options* above the chat, folded until clicked): the last 30 runs, in `.graphelier/runs` next to the project (`.relay/runs` when it has runs from before) (scrubbed, ignored by git), each with the first line of what was asked: *Open*, *Compare*,
delete. **Timeline:** a lane per node; *Export trace* (structure only, as JSON). Run files can be large;
`GRAPHLR_EVENT_CHARS` sets the text kept by runs of a project folder (600 by default, 0 = all).

## Pause, step, retry

**Pause** holds before the next step; **Step**, **Continue**; *Pause after each step*. *Retry from here* re-runs from the
state before a node, reading your edits, while that run's process is alive (not for runs from an earlier session;
same Mock / Live mode). `GRAPHLR_CHECKPOINTS=0` turns Pause and Retry off. IDE only.

## Saving: project folders

**Save** writes `graphelier.workflow.json`, `graphelier.layout.json`, `prompts/`, `nodes/`, `tools/` and `runner/graphelier_run.py`;
a new folder also gets `README.md`, `.env.example` and `.gitignore` (written once). Outside edits are noticed within a
second; with unsaved changes, **Review changes…** merges side by side, or *Reload from disk* / *Keep my changes*.
`.graphelier.json` single files still open and save, and are watched the same way, with the same **Review changes…** (the
file is shown in parts, as a folder would hold it); **Save** never writes over an edit of the file you have not seen.

## Running outside Graphelier (CI, servers)

```bash
python runner/graphelier_run.py run graphelier.workflow.json
```

Also `validate` and `graph`. No Graphelier install needed; variables come from the environment. Human input needs
`--human file:answers.json` or `default`, else exit code 3. `--events`, `--output`, `$GITHUB_STEP_SUMMARY`. No pause,
step, breakpoints or retry. *Export > Save and update runner* refreshes the runner.
**GitHub Actions** (New dialog or Export): a `smoke` job (mock model, no secrets) and a manual `run` job.
Graphelier runs use the same runner code; `GRAPHLR_RUN_MODE=codegen` runs the generated module instead.

## Export to Python

A graph built in Graphelier: *Runner project (folder)* or *Python module (.py)*. An imported graph: writes `<name>.graphelier.py`
beside the original, which is never changed. An unedited import is an exact copy of your file (a custom workflow class is
converted instead). After an edit, only wiring statements (and routers you edited) are rewritten, new nodes get stubs;
comments between wiring statements are lost. If the builder cannot be edited in place, the new graph is appended as
`graphelier_app`.

## Importing Python

Open a `.py`, drop it on the window, or pass it on the command line. Nothing is executed.
Read: `StateGraph` / `MessageGraph` / `Graph` builders, `add_node`, `add_sequence`, edges and joins, conditional edges
(simple `if/elif/else` routers become editable rules; others stay opaque), `Command` / `Send` targets (dashed,
display only), `Workflow(agents=…, routes=…)` objects, and the functional API (`@entrypoint` / `@task`, as a picture of the calls with
branches and loops).
What cannot be mapped is listed in *Import notes*.

## Command line

`graphlr [file.py]`, `--version`, `--dump file.py`, `--export file.py|dir`, `--export-project`, `--validate-project`, `--convert-project`, `--show-settings`,
`--check-tools`, `--update-tools`.

## Installing and building

From source: `cargo run --release`. `./build_production.sh [macos|linux|windows|all]` writes archives, and a `.pkg` installer for macOS, to `dist/`
(macOS needs a Mac; the signature is ad-hoc unless `CODESIGN_IDENTITY` is set; no notarisation).
**Limits.** Windows builds have not been tested. Icons are stand-ins for the design's.
