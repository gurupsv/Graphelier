# Relay · Agentic Workflow IDE (Rust)

A native desktop implementation of the Figma design **Relay · Agentic Workflow IDE**,
built with [`eframe`/`egui`](https://github.com/emilk/egui) 0.38.

```
cargo run --release
```

The window opens at the design size (1440 × 920). Every region is placed at the exact
coordinates, sizes, colours and radii read from the Figma frame (node `2:2`).

## Building a workflow from scratch

Several workflows can be open at once: each has its own **tab** above the canvas (graph, selection, zoom,
unsaved state and run are per tab; a run keeps going while you work in another tab). `Ctrl/Cmd+N` or **+**
opens a new tab, **Open** puts a file in a new tab (or replaces an untouched one, and switches to the tab if
the file is already open), `Ctrl/Cmd+W` or **×** closes a tab (asks to save when it has changes), and
`Ctrl+Tab` / `Ctrl+Shift+Tab` cycle through them.

1. **New** gives an empty canvas with Start and End.
2. Drag blocks from the library: **AI agent**, **Tool** (a Python step), **Update state**,
   **Human input**, **Conditional** (a decision), **Merge**, **End**.
3. Drag from a block's output port to another block's input to set the flow. Click an edge to choose
   *as soon as the source finishes* or *after all joined sources finish* (parallel branches).
4. Select a block to configure it in the inspector:
   * **AI agent** – model (`provider:model`), system prompt, user message with `{state.key}`
     placeholders, temperature, tools, conversation history, the state key that receives the answer.
   * **Conditional** – branches named and ordered by you, decided either by Python rules over
     `state.key` or by a model that reads each branch's description.
   * **Tool / Update state / Human input** – the Python body, the keys to set, or the question to ask.
   * AI agent – "Context from earlier steps": tick the outputs of other steps (for example the preflight's report) and they are added under the message as labelled sections, left out while empty.
   * AI agent – "Keep last tool results": once a long tool-using run passes a token limit, older tool results are replaced by a short note before each model call, so the model stops re-reading every file it opened (off by default).
   * Any block – retry attempts and pause-before/after breakpoints.
5. **State & tools** tab: the state schema (with reducers such as chat messages), the tools agents may
   call (`@tool` functions; presets included, plus a built-in `bash` tool that runs shell commands in the project directory); each tool folds to one line with its chevron, and *Collapse all* / *Expand all* fold the whole list, the checkpointer and recursion limit, and a live preview
   of the generated Python. The `bash` tool starts commands in the project directory (the folder of the saved
   `.relay.json`, or of the imported `.py`; override with a `RELAY_PROJECT_DIR` variable). It is not a sandbox: it can
   reach any file your user can, so enable it only for agents you trust. The `codegraph` tool answers questions about
   the code from the project's CodeGraph index (`codegraph init` once in
   the project directory; Relay never builds the index).
   **+ Add tool…** also offers ready-made *Project files* tools for coding agents: **List directory** (`list_dir`), **Read file**
   (`read_file`, numbered rows, 300-line windows), **Search files (grep)** (`grep`, regex with globs and context),
   **Git diff** (`git_diff`, uncommitted changes including new files) and **Edit file** (`edit_file`: replace text, replace lines you
   have read, or insert lines; stale line numbers are refused, CRLF files and permissions are kept, writes are atomic) and **Write file**
   (`write_file`: create a file or replace it completely; replacing a long file with a fragment is refused unless `allow_shrink` is set).
   They work inside the project directory (same rule as `bash`): paths outside it, `.git` and secrets files (`.env`, `*.pem`, …) are refused,
   and failures come back to the model as `error: …` text. They are adapted from a coding-agent framework and are ordinary tools of
   the workflow, so you can edit their code here. `edit_file` and `write_file` change files: give them only to agents that should.
   **Run shell** (`run_shell`) runs a command in the project directory with a policy on top of what the built-in `bash` does: git is read-only,
   network / GitHub / privileged tools (curl, gh, ssh, sudo) are refused, destructive commands outside the project, `cd` out of it, secrets files and
   commands that change files (`sed -i`, redirects, `cp`) are refused, API keys and tokens are not in the command's environment, and a long
   output keeps its start and end (progress lines dropped). Tune it in the Environment table: `RELAY_SHELL_TIMEOUT` (default 180 s),
   `RELAY_SHELL_MAX_TIMEOUT` (900 s), `RELAY_SHELL_KEEP_ENV` (variables the command may see), `RELAY_SHELL_DENY_EXTRA` (regexes to refuse),
   `RELAY_SHELL_POLICY=off`. The policy is a guard rail for a model that makes mistakes, not a sandbox.
   A third group, **Code graph**, adds **Code explore**, **Code search**, **Code node**, **Code calls** and **Code tests** (`code_explore`,
   `code_search`, `code_node`, `code_calls`, `code_tests`): questions answered from the project's CodeGraph index (symbols, source, callers,
   impact, which tests to run). They need the `codegraph` command and an index (`codegraph init` once in the project directory); Relay
   never builds it, but an existing index is brought up to date (`codegraph sync`, well under a second) before each query, so the
   answers include edits made by the file tools. The built-in `codegraph` tool is the same as **Code explore** without that sync.
6. **Save** (`Ctrl/Cmd+S`) writes a `*.relay.json` project; **Export** writes a runnable LangGraph module.
7. **Run workflow** (`Ctrl/Cmd+Enter`; the button, the **Mock | Live** switch and the run status sit at the right end of the tab row, so they are there on every tab, and the button becomes **Stop** while a run is going) generates the module and runs it with your Python
   (needs `pip install langgraph langchain langchain-anthropic`, or the provider you use). The **Run**
   tab shows each node's result live, asks you when a Human input block pauses, and badges the nodes
   on the canvas. The **Mock | Live** switch (Mock is the default) decides whether the run uses an offline fake
   model without an API key, or real models using the API keys from the Environment section (see below) or
   your shell. Relay remembers your choice when you restart. The log shows one line per model call and its tool
   calls, opens the details on a click, and folds the earlier turns of a long loop into one row.
   A strip of figures shows the model and tool calls, input tokens (with the cached part when the provider reports
   it), output tokens (with the reasoning part), where the time went and how fast the prompt grows. Under the
   header a row of node chips filters the log to one node. When one node keeps making similar tool calls, or a
   model call takes far longer than usual, a band says so; *Auto-stop on repeats* (Options) can end the run
   after 5, 8, 12 or 20 repeats. *Use Responses API* (Options, Live runs) makes OpenAI and Azure OpenAI models created with `init_chat_model` use OpenAI's Responses API; your choice is remembered, and code that builds `ChatOpenAI(...)` itself is unchanged. Everything the run prints passes a scrubber first: values of secret variables,
   common key formats, `password=…` and private keys are replaced by `••••••` before they reach the log.
   **History, timeline and compare.** Every run is saved (after the scrubber) in a hidden `.relay/runs` folder next to
   the project (the last 30; the folder ignores itself in git). *History* on the left lists them with outcome, time,
   calls and tokens: *Open* shows a saved run as if it had just run (log, result, node colours on the canvas), *Compare*
   measures the run on screen against it (totals, per node, final state; less time and fewer tokens count as better).
   Tick runs (or *Select all*) and press *Delete n*, then *Yes, delete*, to remove them from the disk for good; the run
   still being recorded can't be ticked.
   *Timeline* draws one lane per node with a bar per execution and a mark per model call, tool call and error; click a
   bar to open it in the log. A band names a failed or waiting node and offers *Show in log*, *Copy error*, *Run again*.
   *Export trace* saves the structure of the run (no prompts or tool output) as one JSON file to share.
   **Pause, step and retry.** *Pause* (next to Stop, on every tab) holds a running workflow before its next step; a node that
   is running finishes first. While it is held, the log shows the state so far and *Step* runs one step and holds again,
   *Continue* lets it go on. Options → *Pause after each step* holds the next run before its first step. After a run has
   ended (finished or failed, not stopped), hover a node in the log and press *Retry from here*, or *Retry from <node>* in
   the red band: the workflow is read again (so your edits count, and so is the Environment table) and runs on from the
   state saved just before that node; the steps before it are not repeated. A retry is a run of its own in the history.
   It needs the Python process of the run, which stays alive until you start another run, open a saved run or close the
   tab, so a saved run from an earlier session can't be retried, and the retry must use the same Mock / Live mode.
   Relay gives a graph without a checkpointer an in-memory one for this (`RELAY_CHECKPOINTS=0` in the Environment turns
   Pause and Retry off); all steps' states are kept in memory while the process lives.

### Example: `workflows/dev_pipeline.relay.json`

A ready-made preflight → developer → tester → reviewer → finalizer workflow (open it with **Open**). Preflight
sends invalid requests straight to the finalizer; the tester and the reviewer can send work back to the developer.
Each agent's prompt names the tools it has and which to use for what: `code_explore` to find code, `read_file`, `grep` and
`git_diff` to read, `edit_file` / `write_file` to change files, and `run_shell` only for builds, tests and `git status`. Keep
the prompt in step when you change an agent's tools: models otherwise fall back on shell commands. The user messages already
pass the right state keys between agents.

### Environment variables and the default model

The **State & tools** tab has an **Environment** section with two lists:

* **This workflow**: saved in the project file; use it for a base URL or model that belongs to one
  workflow (for example `OPENAI_BASE_URL`).
* **Global**: stored on this computer in `~/Library/Application Support/Relay/settings.json` (macOS),
  `$XDG_CONFIG_HOME/relay/settings.json` (Linux) or `%APPDATA%\Relay\settings.json` (Windows), readable only by
  you, and applied to **every run from every tab**. Use it for `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, ...

A workflow variable overrides a global one of the same name; both override the environment Relay was started
from. "Add variable…" offers presets (OpenAI key + base URL, Anthropic, Groq, Gemini, `LLM_MODEL`). Mark a
variable **secret** to mask it: secret values are never written to the project file or to exported Python
(the generated code only reads `os.environ`; the module docstring lists the variable *names*). "Copy
.env.example" gives you the names for your own `.env`.

**Design rule:** Relay never hardcodes settings for you. Anything that needs a value (keys, base URLs, model,
tracing options such as `LANGFUSE_FLUSH_INTERVAL=1` for faster Langfuse uploads) is a variable you set in the
Environment table; the runner and the generated code only read it.

**One provider for every agent:** the workflow's **Default model** (State & tools → Workflow) is used by every
agent and LLM router whose own model field is empty. It defaults to `$LLM_MODEL|anthropic:claude-sonnet-5-5`,
meaning "read the model from the `LLM_MODEL` variable, else use Claude Sonnet". Set `LLM_MODEL=openai:gpt-4o`
(plus `OPENAI_API_KEY`, and `OPENAI_BASE_URL` for a compatible server) and all agents switch provider. Any model
field accepts `provider:model`, `$NAME` or `$NAME|fallback`. Before a real run Relay lists keys that look
missing for the providers in use.

**Model timeout and retries:** set `LLM_TIMEOUT` (seconds per request) and `LLM_MAX_RETRIES` in the Environment table (Add variable →
*Model timeout and retries*) and every model call, agents and LLM routers alike, is created with `timeout=` and `max_retries=`. Unset keeps
the provider's own defaults. The generated Python reads them with a small `_llm_options()` helper, so exported code behaves the same
outside Relay. This is the model-call level; a node's *Retry attempts* in the inspector re-runs the whole node.

**Watching a run:** while a workflow runs, the node being worked on pulses on the canvas with a spinner, and a
pill under it says what it is doing ("calling claude-sonnet-5-5 · 3.2s", "tool bash · 0.4s"). Finished nodes get a
green dot (hover for time, model and tool calls, tokens, output), a failed node a red one. The Run tab
groups its log by node: one row per node run (status, name, time, model and tool calls, tokens) that folds
first the system and user prompts the node's model was given (once per run of the node, secrets removed; also in saved
runs), then its model calls (reply, tokens; "prompt" shows what was sent), tool calls (input and output) and result. Running
and failed nodes are open, finished ones folded (click a row, or "Expand all" / "Collapse all"). Code-like text scrolls sideways in its own block
(or wraps with "Wrap"); long output is cut with "Show more lines"; "copy" appears when you hover an entry.
Filter chips (All, Nodes, Model, Tools, Errors), a search box, "Follow" (stay at the newest line, with "Jump to
latest" when you scroll away) and "Copy log" are above the log. Run / Stop and the status sit in a bar at the top;
the input is folded once a run starts, and the divider between input and log can be dragged. The "Result" tab holds
the final state.

**Observability (Langfuse):** set `LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` (preset "Langfuse tracing" in
"Add variable…"; add `LANGFUSE_HOST` for a self-hosted instance) in Environment or in the shell that started
Relay, and install `langfuse` in the Python you run with (`pip install langfuse`). Every run from Relay is then
traced: nodes, LLM calls and tool calls. The State & tools tab (Observability) and the Run tab show whether
tracing is on. `RELAY_LANGFUSE=0` turns it off. Only runs from Relay are traced; the exported module has no
Langfuse code, so a graph you run yourself needs its own callback handler.

The analysis of what LangGraph offers and what is built is in
[`docs/LANGGRAPH_CAPABILITIES.md`](docs/LANGGRAPH_CAPABILITIES.md).

## What works

| Area | Behaviour |
| --- | --- |
| **Node library** | Shown on the Graph tab only. Live search (`/` focuses it). Drag a card onto the canvas, or click it to drop a node at the centre of the view. |
| **Canvas** | Pan (drag the background, scroll, or the Pan tool), zoom (Ctrl+scroll, pinch, or the zoom box), fit-to-view, 16 px dot grid, snap-to-grid while dragging nodes, minimap (click or drag to move the viewport). Nodes show run badges (green = finished, amber = paused); hover a badge to see what the node produced, and how many times it ran in a loop. |
| **Nodes & edges** | Drag nodes. Drag from an output port to another node's input port to connect (the Connect tool lets you drag from anywhere on a node). Click an edge to select it. `Delete` removes the selection. |
| **Inspector** | Shown on the Graph tab only. Per-kind configuration forms (see above), renaming (the function name follows the display name for nodes made here), connections, last run output, notes. |
| **State & tools** | Edit state fields and types, tools, workflow name/description, checkpointer, recursion limit; preview generated code. |
| **Status bar** | Real validation: unconnected outputs, unreachable nodes, invalid or duplicate names, agents without model/output key, unknown tools, … |
| **New / Open / Save** | New workflow; open `.py` (LangGraph code) or `.relay.json`; save a project. Unsaved-changes prompt. |
| **Export** | A graph built here: writes a LangGraph module (asks where once). An imported graph: writes `<name>.relay.py` next to the original (never overwrites it). |
| **Run** | Runs the generated module in a Python child process, streams node updates, supports human input and breakpoints, Stop. |

Shortcuts: `Ctrl/Cmd+N` new tab · `W` close tab · `Ctrl+Tab` next tab · `O` open · `S` save (`Shift+S` save as) · `Enter` run · `V` select · `H` pan · `C` connect · `A` add node · `/` search · `Del` delete.

## Importing existing Python

```
cargo run --release -- path/to/graph.py     # open a file at start-up
```

or click **Open**, press `Ctrl/Cmd+O`, or drop a `.py` (or `.relay.json`) file on the window. There is also a
headless mode: `relay --dump file.py` prints what was understood, and `relay --export file.py` prints
the code Export would write (also for a `.relay.json` project).

The parser is a small dependency-free Python reader (`src/pysrc.rs`, `src/importer.rs`); it never
executes your code. It understands the LangGraph *builder* API:

| In the source | On the canvas |
| --- | --- |
| `StateGraph(State)` / `MessageGraph` / `Graph`, incl. `self.graph`, a builder inside a function, constants for node names | the graph (the builder with the most calls wins; others are reported) |
| `add_node("name", fn)`, `add_node(fn)`, `add_sequence([...])` | nodes (kind guessed from the name; exported docstrings `Name (AI agent)` restore it) |
| `add_edge(a, b)`, `set_entry_point`, `set_finish_point`, `START` / `END` | edges |
| `add_edge(["a", "b"], "c")` | a *Merge* node with join edges |
| `add_conditional_edges(src, router, {...})`, `set_conditional_entry_point` | a *Conditional* node; `if/elif/else` routers become editable rules, other routers (e.g. `tools_condition`) are kept as opaque rules |
| `Command[Literal[...]]`, `Command(goto=...)`, `Send(...)`, `add_node(..., destinations=...)` | **dashed** edges (decided at run time; shown, never exported) |

Files that describe their flow with a `Workflow(agents=[...], routes={...})` object are read too (Export then
writes plain LangGraph). If a file can't be opened, a dialog explains why.

What can't be mapped is listed in the *Import notes* card (top right of the canvas); nothing is
dropped silently.

### Export of an imported graph

Export patches your original source instead of regenerating it: imports, the state class, node
function bodies and helpers are kept byte for byte; only the `add_node` / `add_edge` /
`add_conditional_edges` statements are rewritten (comments sitting between them are not kept), routers you
edited are rewritten, and nodes you added get a stub function. If the builder code can't be edited in
place (a chained `StateGraph(S).add_node(...)` statement, or calls inside a loop/`if`), the original file is
kept as it is and the new graph is appended as `relay_app`. The result goes to `<name>.relay.py`; the file
you imported is never modified.

Checked against real LangGraph 1.x: the importer's edge sets equal `app.get_graph()` on the sample files in
`fixtures/` (except a `for`-loop that adds edges, which is reported), and exported files compile and produce
the same graph.

## Known gaps vs. the Figma design

* **Icons and fonts are stand-ins.** The icon SVGs and the Inter / IBM Plex Mono fonts could not be
  downloaded while building, so icons are drawn with the egui painter (`src/icons.rs`) and text uses egui's
  bundled fonts with weight approximated by overdraw. Layout, colours and metrics match the design;
  glyph shapes and type rendering do not match pixel for pixel.
* "Run workflow" validates the graph but is not connected to a runtime.
* The "Top to bottom" orientation control is display-only; left-to-right layout isn't implemented.

## Layout

```
src/
  main.rs       window + startup
  app.rs        state, layout, shortcuts, toasts
  docs.rs       open workflows (document tabs): Doc, switch / open / close
  theme.rs      design tokens + text helpers
  icons.rs      painter-drawn icons
  model.rs      graph model (nodes, rules, edges, validation)
  canvas.rs     canvas, edges, ports, minimap, floating controls
  library.rs    node library panel
  inspector.rs  node inspector: per-kind configuration forms, edge inspector
  settings_view.rs  "State & tools" tab: state schema, tools, settings, code preview
  runview.rs    run state + "Run" tab (input, live log, human replies)
  runner.rs     runs tools/relay_runner.py in a child process, streams JSON events
  ui_kit.rs     small form widgets
  chrome.rs     project bar, tabs, status bar
  nodegen.rs    Python for nodes built here (agents, routers, tools, imports, helpers)
  tooltpl.rs    the ready-made project file tools of "+ Add tool…" (Python in tooltpl/*.py)
  export.rs     LangGraph (Python) export; patches imported source
  project.rs    *.relay.json save/load
  json.rs       dependency-free JSON reader/writer
  pysrc.rs      tolerant Python tokenizer + expression parser
  importer.rs   LangGraph builder code -> graph
  layout.rs     layered auto-layout used after an import
fixtures/       sample LangGraph files and a Relay project (authoring_demo.relay.json) used by the tests
tools/          check_langgraph.py, check_authoring.py (ground truth vs. real LangGraph), relay_runner.py
docs/           LANGGRAPH_CAPABILITIES.md
```

## Swapping in the real assets

Drop the Figma SVG exports and font files into `assets/`, add `egui_extras` (with the `svg` feature)
and replace the calls in `icons::paint` with `egui::Image` draws; register the fonts with
`egui::Context::set_fonts`.
