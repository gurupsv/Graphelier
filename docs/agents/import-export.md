# Import and export

Read before changing the parser, importer, exporter or layout. Paths are relative to the repository root. Start at
[AGENTS.md](../../AGENTS.md).

## Import pipeline (`pysrc.rs` -> `importer.rs` -> `layout.rs`)

The importer never executes Python. `import_python(src, path) -> Result<Imported, String>`:

1. `pysrc::lex` / `logical_lines` produce tokens and logical lines (brackets and triple quotes span
   physical lines). `parse_expr` builds `Expr` (`Str, Name, Num, Attr, Call, Dict, List, Tuple, Subscript,
   Bin, Other`); anything it does not understand becomes `Expr::Other(raw)`. It must **never panic**
   and has a recursion cap (64): keep both properties (there are tests).
2. Scope tracking (def/class stack), collection of function definitions (`DefInfo`: span incl.
   decorators, docstring, return annotation, first non-self parameter) and module string constants
   (`resolve_str`; `START`/`END` resolve to `__start__`/`__end__`).
   `find_def(expr, line)` finds the function a node or router names as Python would from that line, because several can
   share a name: a plain name through the functions around the line, then the module (never a method); `self.x` / `obj.x`
   in the class of the object (`class_of`: an assignment `obj = Cls(..)`) and its bases in the file. Imported, or not to be
   told apart: `None`, so the node has no code rather than another function's. Fixture `same_name_functions.py`.
3. Builder detection: `X = StateGraph|MessageGraph|Graph(...)`, also `self.graph = ...`, builders in
   functions and chained calls. If there are several builders, the one with most calls wins and a
   warning is added.
4. Pass 1 registers nodes (`add_node` variants, `add_sequence`); pass 2 builds edges (`add_edge`,
   joins, `set_entry_point`, `set_finish_point`, `add_conditional_edges`,
   `set_conditional_entry_point`); pass 3 adds `Dynamic` edges from `Command[Literal[..]]`, `goto=`,
   `Send(`, `destinations=`.
5. Routers: `decompose_router` turns `if/elif/else` + `return "key"` chains into editable rules
   (conditions normalised by `normalize_cond` to `state.key ...`). Anything else (e.g.
   `tools_condition`, routers with loops) becomes *opaque* rules named after the map keys. Routers are
   deduplicated by (function, destinations) so one router can have several incoming edges.
6. Node kind: exported docstring marker first, then `ToolNode(..)` (call or assigned name) -> Tool node, otherwise
   `infer_kind` name heuristics (default `Tool`). `model_steps` turns a node that only looks like an agent into a Model
   when its branch leads to a Tool node that comes back to it.
   Display names via `humanize`.
7. `Provenance` (stored in `Graph.provenance`) keeps what Export needs: the full source, the byte spans
   of the wiring statements, the builder expression (`builder`), indentation, `defs_at` (where new
   functions may be inserted), the verbatim `add_node(...)` argument text per node (`NodeSrc.args`),
   per-router info (`RouterSrc`: callable, def span, original rules, `had_map`, `attributes`: the state is an object, so conditions keep `state.k`), `uses_start` /
   `uses_end`, `module_level`, and a `blocker` string when in-place patching is unsafe.
   If no `StateGraph` builder exists, `import_workflow_framework` reads a `Workflow(agents=[..], routes={..})`
   object instead (agents -> `Agent` nodes via `node=`/`name=`, `route(fn, "a", "b")` -> router, `END` -> edge to
   End, `start=` strings -> Start edges, extra ones dynamic). Such graphs have **no provenance**: Export writes
   plain LangGraph. After that `import_functional` reads a functional-API module (`decorated`: top-level defs with
   `@task` / `@entrypoint`, `@task(name=..)` naming the task): tasks -> nodes (`infer_kind`), Start -> tasks -> End
   joined by **dynamic** edges from `Flow`, which follows the entrypoint's statements by indentation (`if` / `match` / loops /
   `return` / `break` / `gather`, tasks started without `.result()` or `await` run side by side, and calls inside
   tasks) and follows calls into the plain functions that lead to a task (`task_helpers`, at most `HELPER_CALLS`
   calls; a method is not followed), with warnings for the form, extra entrypoints and tasks never called. No provenance either. Fixtures `functional_api.py` and `functional_helpers.py`; `check_langgraph.py` compares
   the task names (`task.func.__name__`) with Graphelier's nodes for such modules and checks that their export compiles.
   Failed opens set `App.open_error`, shown in a modal (not a toast).
8. `layout::auto_layout` assigns coordinates (cycle-safe layered layout; End sinks to the bottom).

Everything unsupported must produce a **warning** (shown in the Import notes card), not a silent
drop. Warnings are `Imported.warnings: Vec<String>`; messages start with `line N:` where known.

Builder calls directly inside `for x in <literal list>:` (also `for a, b in [(..), ..]`, or a name assigned such a list)
are expanded (`loop_rows`); the file then has a blocker, so Export appends. `compile()` (`compile_options`):
literal `interrupt_before` / `interrupt_after` become the nodes' breakpoints, an in-memory checkpointer the workflow
setting, anything else a warning. The source's `compile()` is never rewritten, so changed breakpoints block patching
(`Provenance::breakpoints`).

Known unsupported (reported): comprehensions, other loops, non-literal names, builders created dynamically, subgraph
internals.

## Export (`src/export.rs`)

`export::plan(graph, workflow_name, cwd) -> Plan { path, code, note }` decides what a run executes, and
`export::export_plan` what Export writes. They differ only where an unedited import cannot be run as its file stands
(appended or regenerated code): Export then writes the copy.

* **No provenance** (graph built in the UI): `langgraph_python` generates a full module
  (`State(TypedDict)`, router defs, stub node functions, wiring, `app = graph.compile()`) in
  `<cwd>/<slug>.py`. Router function is named exactly the node's `ident`.
* **Imported graph**: `patch` edits the original source: all wiring statements are deleted except the
  last, which is replaced by the regenerated wiring; stubs for new nodes and routers are inserted at
  `defs_at` (before the builder code, so names exist). Only routers whose `rules` differ from
  `RouterSrc.rules` are rewritten (opaque routers whose rules reference the original function are kept
  and a `<ident>_graphelier` function is added). Existing nodes reuse the original `add_node` argument text.
  Unchanged `add_conditional_edges` calls keep their original "no path_map" form (`had_map`).
  The output file is always `<stem>.graphelier.py` next to the source (an existing
  `<stem>.relay.py` keeps its name); **the imported file is never
  written**.
* If `Provenance.blocker` is set (chained statement, calls in loops/ifs, wiring before the
  constructor), `append` keeps the file as is and appends `graphelier_graph` / `graphelier_app` (only for
  module-level plain-name builders); otherwise it falls back to `langgraph_python` and says so in
  `Plan.note`.
* **Unedited** (`export::unedited`): the code made of the graph equals the code made of the source imported afresh. So
  an edit that does not reach the code (moving a card, the workflow's name over a patch) still gives the copy. A
  Functional API import has no provenance; it keeps `Graph.original` for this. A converted workflow class keeps neither.
* `EdgeKind::Dynamic` edges are skipped; `Join` edges are grouped into `add_edge([..], to)`.
* Invariant: an untouched imported graph exports **byte-identically** (tests
  `export_writes_an_unedited_import_as_a_copy`, `untouched_graph_exports_identically`, `its_own_export_round_trips`).
  Do not regress this.
* Known loss: comments located between the original wiring statements, and original constants
  (`CHECK`) are replaced by their string value in regenerated statements.

## Modules

### `src/pysrc.rs`

dependency-free Python tokenizer + tolerant expression parser

### `src/importer.rs`

LangGraph builder code -> Graph (+ Provenance for patching); importer tests

### `src/layout.rs`

layered auto-layout for graphs without coordinates (imported code). A router's targets are visited and ordered by port.
Handoff and "asks" links count as edges for a node that no edge reaches. Left to right, the gap after a router is
widened to hold its longest branch name; a gap also grows with the lines that turn in it.

* `arrange_selection` runs `auto_layout` on a copy holding only the chosen blocks and the edges among them, centres the
  result where they were, then `clear_shift` moves it as one off any other card (`CLEAR` apart). Other blocks never move.
* A straight chain of more than `COLUMN` (8) blocks is folded into columns (rows, left to right) of at most that many
  (`Ranked::chains`: one block per layer, no loop or longer link running past). A fixed length on purpose: no search for
  an aspect ratio (patent, `docs/AUTO_LAYOUT_DESIGN.md`). `route::plain` runs a line that goes back up through the lane
  between two cards when it is at least `WIDE_LANE` wide.
* An edge that skips layers, or loops back, gets a narrow placeholder in each layer it passes: a free lane.
* Order in a layer: barycentre sweeps plus swaps of neighbours, keeping the fewest crossings. Positions: least squares
  keeping that order (`fit_in_order`), lanes pulled hardest so they run straight.
* Lanes help some graphs and hurt others, so `auto_layout` tries six arrangements (lanes for skipping edges or not;
  loop lanes anywhere, at the far end, or none), routes each with `route::route` and keeps the one with the tidiest
  lines (crossings, then turns, then length). It therefore costs six routings: about 55 ms for 100 nodes in a release
  build, ten times that in a debug build.
* The tidiness test (`laid_out_workflows_stay_tidy`) has ceilings; change them only with a reason.

### `src/export.rs`

Graph -> LangGraph Python: from scratch, or by patching imported source
