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
   * Any block – retry attempts and pause-before/after breakpoints.
5. **State & tools** tab: the state schema (with reducers such as chat messages), the tools agents may
   call (`@tool` functions; presets included), the checkpointer and recursion limit, and a live preview
   of the generated Python.
6. **Save** (`Ctrl/Cmd+S`) writes a `*.relay.json` project; **Export** writes a runnable LangGraph module.
7. **Run workflow** (`Ctrl/Cmd+Enter`) generates the module and runs it with your Python
   (needs `pip install langgraph langchain langchain-anthropic`, or the provider you use). The **Run**
   tab shows each node's result live, asks you when a Human input block pauses, and badges the nodes
   on the canvas. "Offline mock model" (on by default) runs without an API key; turn it off to call real
   models using the API key in your environment.

The analysis of what LangGraph offers and what is built is in
[`docs/LANGGRAPH_CAPABILITIES.md`](docs/LANGGRAPH_CAPABILITIES.md).

## What works

| Area | Behaviour |
| --- | --- |
| **Node library** | Live search (`/` focuses it). Drag a card onto the canvas, or click it to drop a node at the centre of the view. |
| **Canvas** | Pan (drag the background, scroll, or the Pan tool), zoom (Ctrl+scroll, pinch, or the zoom box), fit-to-view, 16 px dot grid, snap-to-grid while dragging nodes, minimap (click or drag to move the viewport). Nodes show run badges (done / waiting). |
| **Nodes & edges** | Drag nodes. Drag from an output port to another node's input port to connect (the Connect tool lets you drag from anywhere on a node). Click an edge to select it. `Delete` removes the selection. |
| **Inspector** | Per-kind configuration forms (see above), renaming (the function name follows the display name for nodes made here), connections, last run output, notes. |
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
