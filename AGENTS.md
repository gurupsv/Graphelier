# AGENTS.md

Guidance for coding agents (and humans) working on **Relay**, a native Rust desktop app that is a
visual editor for LangGraph (Python) workflows. It implements the Figma design *Relay · Agentic
Workflow IDE* (file key `u1BasMlWhDbQQ427a1qaA5`, node `2:2`, frame 1440×920) and can import and
export LangGraph code.

Read this file first. `README.md` is the user-facing description; this file is the working manual.

## 1. Quick facts

| | |
| --- | --- |
| Language / edition | Rust 2021 (binary crate `relay`, no library target) |
| UI | `eframe` / `egui` **0.38.1**, immediate mode, almost everything drawn with the `Painter` |
| Other dependency | `rfd` 0.18 (native "open file" dialog). Nothing else: the Python parser is hand written |
| Run | `cargo run --release` or `cargo run --release -- path/to/graph.py` |
| Test | `cargo test` (189 tests, incl. headless UI smoke tests and a real Python run when `langgraph` is installed) |
| Lint | `cargo clippy --all-targets` must print **zero** warnings |
| Headless | `relay --dump file.py`, `relay --export file.py` (see section 6) |
| Ground-truth check | `python tools/check_langgraph.py` (needs `pip install langgraph`) |

Definition of done for any change: `cargo test` passes, `cargo clippy --all-targets` is clean, and,
if import/export code changed, `python tools/check_langgraph.py` exits 0 (it cannot load
`fixtures/workflow_object.py`, which targets a custom framework: pass the other files explicitly), and if code
generation changed, `python tools/check_authoring.py` exits 0.

## 2. Repository layout

```
Cargo.toml / Cargo.lock
README.md              user documentation
AGENTS.md              this file
src/
  main.rs       entry point, window options, CLI modes (--dump, --export, <file.py>)
  app.rs        App state, top-level frame layout, shortcuts, toast, import confirm modal,
                import notes card, drag-and-drop, Import entry points
  theme.rs      colour tokens (from Figma), text helpers: text(), measure(), cr(), rgb(), W weights
  icons.rs      painter-drawn icons (stand-ins for the Figma SVGs), 16x16 grid scaled at draw time
  model.rs      Graph / Node / Edge / Rule / Kind / EdgeKind, validation (issues()), port geometry
  canvas.rs     canvas: dot grid, edges (elbow + loop routing, dashed), nodes, ports, minimap, zoom/pan,
                fit_to_view, State-schema tab view
  library.rs    left "Node library" panel + drag-from-library logic
  inspector.rs  right "Node inspector" panel (name, routing rules, connections, scrolling rules view)
  chrome.rs     top bar (New / Open / Save / Export), document tabs, the tab row with the run controls at its right end
                (run status pill, Mock | Live switch, Run / Stop: on every tab), status bar
  pysrc.rs      dependency-free Python tokenizer + tolerant expression parser
  importer.rs   LangGraph builder code -> Graph (+ Provenance for patching); importer tests
  layout.rs     layered auto-layout for graphs without coordinates (imported code)
  export.rs     Graph -> LangGraph Python: from scratch, or by patching imported source
  nodegen.rs    Python for nodes built in Relay: agent / router / tool / human functions, `@tool` defs,
                import lines + `_fmt` / `_text` helpers (added only when missing from the target module)
  tooltpl.rs    ready-made project file tools in the "+ Add tool…" menu (`ToolDef::PROJECT_PRESETS`): `list_dir`, `read_file`, `grep`, `git_diff`,
                `edit_file`, `write_file`, `run_shell`, plus the CodeGraph group (`CODE_LABELS`, `ToolDef::CODE_PRESETS`): `code_explore`, `code_search`, `code_node`, `code_calls`,
                `code_tests`. Python bodies in `tooltpl/*.py` (`prelude.py`, `finder.py`, `lock.py`, `writer.py` and `cg.py` are shared, each tool file ends in `def run():`, `TAIL` calls it
                and turns every failure into an `error: ...` text); `tooltpl/check.py` is the end-to-end test. See section 3, Project file tools
  project.rs    `*.relay.json` save/load (source of truth for graphs built in Relay)
  env.rs        environment variables: `EnvVar`, global settings file (0600, also holds the remembered Mock / Live choice `run_mock`), `merge`, `$VAR|fallback` model refs, `.env.example`
  docs.rs       document tabs: `Doc` (everything per workflow), `App::docs` / `active`, switch/open/close
  json.rs       dependency-free JSON; also parses the runner's event lines
  runner.rs     spawns tools/relay_runner.py (embedded with include_str!), JSON-lines events, stdin replies
  runlog.rs     the "Run" tab UI: status headline, input pane (the Mock | Live switch and Run / Stop live in `chrome::run_controls`), draggable split, grouped log
                (node headers, one-line turn rows, code blocks, filters, search), Result view. Painted headers/tags/times;
                egui layout only for text blocks. `status_line` / `totals_line` are also used by the status bar
  scrub.rs      `Scrubber`: removes secrets (exact values of secret variables, key shapes, `password=` assignments, JSON fields with secret-like
                names, PEM private keys) from every runner event and stderr line before the UI stores it
  runlog Result tab: `RunState::results` (one `NodeResult` per return of a node) is shown node by node (latest open, earlier runs folded) with the whole final state folded at the end
  json.rs (note)  `to_string_readable` lays results out for people (reports as indented text, not `\n` escapes); `RunState::node_out` / `final_state` and the log's result line use it, `final_json` (Copy) stays real JSON
  history.rs    run history on disk: `Recorder` (one `run.jsonl` per run in `<project>/.relay/runs/run-<unix>/`, a `meta.json` once it ended, a `.gitignore`
                with `*` in `.relay/`), `list`, `delete` (by id, only `run-…` folders that `list` shows), `Meta`, `Outcome`, the record builders, UTC date / age text. Keeps `KEEP_RUNS` (30) runs, caps a file at 64 MB
  runreport.rs  pure functions of `RunState`: `timeline` (lanes, bars, call marks), `summary` / `compare_totals` / `compare_nodes` / `compare_state`, `trace_json`
  runpanes.rs   Run tab panes of phase 3: `timeline_view`, `compare_view`, `App::history_list` (tick boxes, Select all, two-step Delete: `App::hist_sel` / `hist_confirm`, UI only; `delete_past` never touches `RunState::recording_id`), `outcome_band` / `outcome_row`, `open_past`, `compare_past`, `export_trace`
  runturn.rs    pure log logic, no egui: turns (a model call plus the tool calls after it), folding of earlier turns
                (`plan`), one-line tool input, `[exit code N]` outcome
  runview.rs    RunState, start/stop/answer/poll, event handling (`apply_event`), log groups, per-node run status for canvas badges (`node_run`, plus `node_count` / `node_preview` for the badge tooltip)
  settings_view.rs  "State & tools" tab (state fields, tools, settings, generated-code preview); a tool card folds to one line (`App::tools_folded`, by name, `built-in:<name>` for built-ins; UI only, not saved)
  ui_kit.rs     plain-egui form widgets used by inspector / settings / run (the canvas stays painter-drawn)
fixtures/       sample LangGraph files; used by importer tests (include_str!) and tools/
tools/
  check_langgraph.py   compares importer/exporter against real LangGraph
  check_authoring.py   exports fixtures/*.relay.json, compiles with real LangGraph, runs with the mock model
  relay_runner.py      the run harness (JSON events on stdout; user prints go to stderr)
docs/
  LANGGRAPH_CAPABILITIES.md   what LangGraph offers vs. what Relay builds
```

Module dependencies (no cycles except the deliberate `model` -> `importer::Provenance` type import):
`main` -> `app` -> {`canvas`, `library`, `inspector`, `chrome`} -> `model`, `theme`, `icons`;
`importer` -> `pysrc`, `model`, `layout`; `export` -> `model`, `importer`.

## 3. Core data model (`src/model.rs`)

* `Graph { nodes: Vec<Node>, edges: Vec<Edge>, state_fields, provenance }`. Node ids are `u32`
  allocated by the graph (`add_node`, `push_node`); never reuse or renumber them: `Provenance` maps
  ids to source text.
* `Kind`: `Start, Conditional, Merge, End, Agent, Tool, UpdateState`. `Kind::label()` is the
  human label (e.g. `"AI agent"`); the exporter writes it into stub docstrings
  (`"""Priority agent (AI agent)"""`) and the importer reads it back (`parse_marker`), so **changing a
  label breaks round-tripping of previously exported files**.
* **A `Conditional` node is a router function sitting between its source node and the destinations**,
  not an edge attribute. Each `Rule` is one output port (`Edge.port` = rule index). A rule whose
  `expr` is `None` is the default branch and is always last (`add_rule` inserts before it).
  Rule expressions are written `state.key == "x"`; export rewrites `state.key` to `state["key"]`.
* `Edge { from, port, to, to_port, kind }` with `EdgeKind`:
  * `Static`: normal `add_edge` / conditional branch.
  * `Join`: one of several sources in `add_edge([a, b], c)`; the target is typically a `Merge` node.
  * `Dynamic`: decided at run time (`Command(goto=..)`, `Send`, `destinations=`). Drawn dashed,
    **never exported** and not validated.
* `Graph::issues()` is the validation shown in the status bar (missing Start/End, unconnected
  outputs, ...). `Graph::connect` replaces an existing edge on the same output port only for
  Conditional sources (other nodes may fan out).
* `port_offsets(n, width)`: horizontal port positions; spacing is 72 px, tightened for many ports.

### Document tabs (`src/docs.rs`)

* The **active** document lives in `App`'s own fields (`graph`, `sel`, `pan`, `zoom`, `run`, `project_path`,
  `unsaved`, ...) so every panel works on "the current workflow". Other documents are parked in `App::docs`
  as `Doc`; `switch_to` swaps them (`capture` / `install`). The slot `docs[active]` is a placeholder: never
  read it. When adding a per-workflow field, add it to `Doc`, `Doc::new`, `capture` and `install`; global UI
  state (tool, snap, search, inspector_open, toast, modals) stays on `App`.
* Always open graphs through `App::open_graph(graph, name, reuse_pristine)`, never by assigning
  `self.graph`. `is_pristine()` (the startup sample or an untouched blank) is replaced instead of keeping a
  useless tab. There is always at least one tab (`close_doc` on the last one leaves a blank workflow).
* Background runs: `RunState::poll` is called for every document each frame (`App::poll_run`), so a run
  continues and finishes while another tab is in front. Closing a tab drops its `Handle`, which kills the
  Python process.
* Layout: `DOCTABS_H` bar between the top bar and the Graph / State & tools / Run tabs.

### Authoring model (graphs built in Relay)

* **Environment (`src/env.rs`)**: `Graph.env` (per workflow, in the project file) and `App.global_env`
  (`settings.json` in `env::config_dir()`, override with `RELAY_CONFIG_DIR`). `env::merge(global, local)` is what
  `Handle::spawn` puts into the Python process environment. **Secret values must never reach project files,
  exported Python, logs or toasts**: `env::to_json(.., false)` drops them, the run log prints names only.
* **Design rule: configuration comes from the environment, never from hardcoded defaults.** A variable that needs
  a value (provider keys and base URLs, `LLM_MODEL`, tracing and tuning knobs such as `LANGFUSE_FLUSH_INTERVAL`
  / `LANGFUSE_FLUSH_AT`, `LANGFUSE_HOST`, ...) is set by the user in the workflow's Environment table (State &
  tools), or in the global one, and is the only place it is "hardcoded". `tools/relay_runner.py`, `runview.rs`
  and generated code only read it (`os.environ`) and must not `setdefault` / inject a value for it. If a
  tunable needs a value to work well, document the variable and the recommended value (README, UI hint,
  or the run log's status line) instead of baking it in. The only variables Relay itself sets are its own
  `RELAY_*` plumbing (`RELAY_PROJECT_DIR`, `RELAY_OPENAI_RESPONSES`, ...), which are not user configuration.
* Model fields (`cfg.model`, `cfg.router_model`) are `provider:model`, `$VAR`, `$VAR|fallback`, or empty = use
  `Settings.default_model` (default `$LLM_MODEL|anthropic:claude-sonnet-5-5`). Always go through
  `Graph::model_of` / `Graph::resolved(node)` before generating code; nodegen turns `$VAR` into
  `os.environ[..]` / `os.environ.get(..)`. Mock runs fill unset model variables with a placeholder.

* **Built-in tools** (`BUILTIN_TOOLS` = `bash`, `codegraph`; `ToolDef::builtin(name)`): not stored in `Graph.tools`.
  `Graph::available_tools()` / `find_tool()` add them to every workflow, `nodegen::tools_for` writes a built-in's `@tool` only when an agent enables it, and a
  tool of the workflow with the same name (State & tools -> "Customize…") shadows it. Commands run through
  `subprocess.run(shell=True, cwd=root, stdin=DEVNULL, timeout)` with `root = $RELAY_PROJECT_DIR or os.getcwd()`, output
  capped at 10 000 characters, ends with `[exit code N]`. `runview::project_dir` (saved `.relay.json` folder, else the
  imported source's folder, else the working folder) is put into `RELAY_PROJECT_DIR` by `start_run` when an agent uses
  `bash`, unless the Environment table already sets it. It is a default directory, **not a sandbox**; the generated
  module stays standalone (falls back to the current folder). Keep `stdin=DEVNULL`: the runner's stdin carries human replies.
  `codegraph(query, max_files=0)` runs `codegraph --no-color explore --path <root> -- <query>` and answers with an error
  (never an index build: indexing is the user's decision) when the command or `<root>/.codegraph` is missing. `start_run`
  sets `RELAY_PROJECT_DIR` when an agent uses any tool whose code mentions it (`Graph::project_dir_tools`: the built-ins, customized copies
  and the project file tools below). The run log then starts with a "Project directory" line naming those tools (also when the
  Environment table supplies the value) and an "Agent tools" line listing each agent's enabled tools: check these first when
  "the model never called tool X". Tests: `export.rs` (generated code), `runner.rs` (real Python;
  the codegraph one is skipped without the `codegraph` command).
* **Project file tools** (`src/tooltpl.rs`, `ToolDef::PROJECT_PRESETS`, the second group of "+ Add tool…"): `list_dir`, `read_file`, `grep`, `git_diff`,
  `edit_file`, `write_file`, distilled from a coding-agent framework's repository-sandboxed tool set. Unlike the built-ins they are **ordinary workflow
  tools** (copied into `Graph.tools`, editable, exported with the workflow; `Graph::add_tool_preset` numbers a name that is taken), so each one is
  a standalone function body with no framework imports: everything resolves inside `RELAY_PROJECT_DIR` (else the current folder), `.git`, links
  that lead out, and secrets files (`.env`, `*.pem`, `id_rsa*`, ...; `.env.example` and `*.pub` are fine) are refused, output is capped with a hint where to
  continue, a missing path gets "did you mean" hints, and a failure is returned as `error: ...` (an exception would abort the run).
  `git_diff` includes new files by adding them intent-to-add to a **throw-away copy of the index**, leaves secrets out, and neutralises hooks, fsmonitor,
  external diff, textconv and the repository's own clean/smudge filters. `edit_file` has text, line and insert modes: line and insert modes make the model
  quote the current text of the line (`first_line` / `after_text`) so a stale number is refused; a wrong indentation of `old` is corrected when exactly one
  place matches; CRLF files and permission bits are kept; writes go through a temp file and rename under a lock on the folder (parallel tool calls); a
  Python / JSON file that stops parsing gets a warning (`writer.py`: lock, atomic write and parse check, shared with `write_file`, which creates folders and refuses to replace
  a file of 30+ lines with under half as many unless `allow_shrink=true`: the framework asked for the same call twice, which needs run state, so this is a flag). Left out on purpose: the framework's run-wide state (undo history, "stuck on this file" refusals,
  write guards, repeat detection), `read_files`, symbol reads, `restore_file`, the cut-off-content check of `write_file`. These tools are a guard rail, **not a sandbox** (a symlink swapped after the check, a
  hostile repository config beyond the filters named above). **`run_shell`** (`run_shell.py`, from the framework's `run_shell`): the built-in `bash` plus a policy, run through `Popen(shell=True)` in a new session
  (the whole process group is killed at the end), stdout and stderr merged, output cut to its first 16 kB and last 48 kB with progress / passing-test lines dropped
  once the head is full, ending with `[exit code N]` (the run log reads that line). `check_policy` is a port of the framework's: git read-only, `deny_bins`, wrappers (`env`, `timeout`, `xargs`...) and
  `sh -c` / `eval` / `find -exec` payloads checked recursively, `rm` / `mv` / `cd` / `find -delete` limited to the project, credential paths and secrets files (`is_secret`) refused;
  `write_reason` refuses commands that change files (heuristic; only a `.log` redirect is exempt, narrower than the framework's `.txt` / `.out`). The command gets an allowlisted
  environment (`child_env`), never keys. Configured by `RELAY_SHELL_TIMEOUT` / `_MAX_TIMEOUT` / `_KEEP_ENV` / `_DENY_EXTRA` / `_POLICY`, read from the environment (design rule). Left out: `repeat`, rerun
  detection, build-output condensing, pipe stripping, the run controller's abort. A guard rail, **not a sandbox**: an interpreter that writes through a path the heuristic does not know gets past it.
  **CodeGraph tools** (`cg.py`, from the framework's `code_graph.py`): thin wrappers over `codegraph explore | query | node | callers | callees | impact |
  implementations | affected` (flags checked against codegraph 1.6.7). `cli()` runs `codegraph sync` and then the query under a lock on `.codegraph/`
  (two syncs at once fail), because an index goes stale after every edit (a new function is "not found" until synced; the framework tracked writes
  with hooks, a template cannot). **Never `init` / `index`**: indexing is the user's decision, as for the built-in `codegraph` tool; a missing
  command or index is an `error:` text. If the sync fails (for example another process holds the lock) the query still runs, with a note that the answer may be
  out of date. The program gets a reduced environment (no API keys) and `DO_NOT_TRACK=1`; file arguments go through `resolve` (secrets, `.git`,
  outside); empty or `not found` answers get the "static index is not proof" note. The framework also appended a long `PROMPT_NOTE` to the system prompt
  of agents with these tools (prefer `code_explore`, then `code_search` / `code_node` / `code_calls`, keep grep for exact text): templates cannot do that,
  so the advice is in the descriptions; paste more into the agent's system prompt if models keep grepping. **Models reach for the shell by habit**: an agent that has `run_shell` next to `read_file` / `grep` / `git_diff` used it for 72% of
  its shell calls to read and search (measured on a saved run), mostly because its prompt still described a two-tool `bash` + `codegraph` setup
  ("there is no edit tool"). So every agent prompt must (1) name each tool the agent has, (2) say which tool replaces which shell command,
  (3) scope `run_shell` to builds, tests, linters and `git status` / `log`, and (4) say commands start in the project root (`cd` out of it is
  refused). The descriptions of `list_dir`, `read_file`, `grep`, `git_diff` and `run_shell` say the same (`tooltpl::tests`), and
  `project::tests::the_dev_pipeline_prompts_name_the_tools_their_agents_have` fails when a prompt of `workflows/dev_pipeline.relay.json` drifts. `check.py` tests them when the `codegraph`
  command is installed. Add a template by adding a label to `tooltpl::LABELS` (or `CODE_LABELS`), a `template` arm and a file;
  keep it standalone (no imports of its own besides the standard library, `os` comes from `nodegen::IMPORTS`) and extend `tooltpl/check.py`. In nested
  helper functions never assign to a tool parameter (`old`, `new`, `path`, ...): that makes it a local and breaks the closure.
* `Node.cfg: NodeCfg` is one flat struct for every kind (agent model/prompts/tools/output key, tool code,
  updates, LLM-router settings, human question/answer key, retry, breakpoints, notes). Defaults per kind:
  `NodeCfg::for_kind`. `Graph.tools: Vec<ToolDef>`, `Graph.settings` (checkpointer, recursion limit,
  description). `Kind::Human` is the `interrupt()` node; its label is part of the docstring marker, same
  rule as above.
* Idents of nodes made in Relay are editable and follow the display name (`slug_ident`) until the user
  edits them; idents of imported nodes (`Graph::is_imported`) are read-only and their cfg is ignored by
  export (their code stays in the source).
* `Graph::all_state_fields()` = declared fields + every key nodes read/write; it feeds the generated
  `State` class and the run input. `default_input_json()` builds the initial run state.
* Placeholders in prompts are `{state.key}` and are filled at run time by the generated `_fmt` helper.
  Rule expressions keep the `state.key` -> `state["key"]` rewrite.
* `NodeCfg.context_keys` (agents): state keys whose values are appended to the user message as `## <Key in words>` sections by the generated `_sections` helper (empty values left out; a key the
  prompt already inserts as `{state.key}` is skipped; the agent's own answer key is labelled "Your previous ..."). This is how a later agent gets an earlier one's output (preflight -> developer / tester / reviewer).
  The inspector lists `Graph::context_candidates` (keys written by other nodes first, then run inputs) as checkboxes. Tests: `nodegen::tests::agents_take_earlier_outputs_as_labelled_sections`, `runner::tests::context_keys_reach_the_model_and_empty_ones_do_not`.
* **Model timeout and retries**: every `init_chat_model(..)` the generator writes (`nodegen::model_call`: agents and LLM routers) ends in `**_llm_options()`, a generated
  helper (`LLM_OPTIONS_HELPER`, added only when missing, like `_fmt`) that reads `LLM_TIMEOUT` (seconds, `timeout=`) and `LLM_MAX_RETRIES` (`max_retries=`) from the environment.
  Unset adds nothing (provider defaults); a non-number raises a `ValueError` naming the variable. Design rule: the values live in the Environment table (Add variable ->
  "Model timeout and retries"), never in the code. Providers whose chat class has no `timeout` / `max_retries` field reject them, which is why they are opt-in. Test:
  `runner::tests::model_timeout_and_retries_come_from_the_environment`.
* `NodeCfg.keep_tool_results` / `clear_after` (agents only, 0 = off): the generated `create_agent` gets `middleware=[ContextEditingMiddleware(edits=[ClearToolUsesEdit(trigger=clear_after, keep=keep_tool_results, ..)])]`,
  so once the conversation passes `clear_after` (approximate) tokens, all but the latest N tool results are replaced by a placeholder before each model call. Every model call re-sends the whole conversation,
  so in a tool-heavy run this is the biggest input-token saving (a long run measured 43M input tokens against 0.3M output). The prompts of such agents must tell the model to keep what it needs in its own notes. Test: `runner::tests::old_tool_results_are_cleared_before_the_model_call`.
* Agents are generated as `create_agent(init_chat_model(..), tools=[..])` wrapped in a node function
  (runner cached with `lru_cache`); the model call is created lazily so importing the module needs no key.
  Temperature is `Option`: unset means "provider default" (some models reject it).
* `nodegen::support_for(code, existing)` adds only the imports/helpers that are missing; export in patch
  mode puts it in front of new definitions at `defs_at`.

## 4. Import pipeline (`pysrc.rs` -> `importer.rs` -> `layout.rs`)

The importer never executes Python. `import_python(src, path) -> Result<Imported, String>`:

1. `pysrc::lex` / `logical_lines` produce tokens and logical lines (brackets and triple quotes span
   physical lines). `parse_expr` builds `Expr` (`Str, Name, Attr, Call, Dict, List, Tuple, Subscript,
   Bin, Other`); anything it does not understand becomes `Expr::Other(raw)`. It must **never panic**
   and has a recursion cap (64): keep both properties (there are tests).
2. Scope tracking (def/class stack), collection of function definitions (`DefInfo`: span incl.
   decorators, docstring, return annotation, first non-self parameter) and module string constants
   (`resolve_str`; `START`/`END` resolve to `__start__`/`__end__`).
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
   deduplicated by (function name, destinations) so one router can have several incoming edges.
6. Node kind: exported docstring marker first, otherwise `infer_kind` name heuristics (default `Tool`).
   Display names via `humanize`.
7. `Provenance` (stored in `Graph.provenance`) keeps what Export needs: the full source, the byte spans
   of the wiring statements, the builder expression (`builder`), indentation, `defs_at` (where new
   functions may be inserted), the verbatim `add_node(...)` argument text per node (`NodeSrc.args`),
   per-router info (`RouterSrc`: callable, def span, original rules, `had_map`), `uses_start` /
   `uses_end`, `module_level`, and a `blocker` string when in-place patching is unsafe.
   If no `StateGraph` builder exists, `import_workflow_framework` reads a `Workflow(agents=[..], routes={..})`
   object instead (agents -> `Agent` nodes via `node=`/`name=`, `route(fn, "a", "b")` -> router, `END` -> edge to
   End, `start=` strings -> Start edges, extra ones dynamic). Such graphs have **no provenance**: Export writes
   plain LangGraph. Failed opens set `App.open_error`, shown in a modal (not a toast).
8. `layout::auto_layout` assigns coordinates (cycle-safe layered layout; End sinks to the bottom).

Everything unsupported must produce a **warning** (shown in the Import notes card), not a silent
drop. Warnings are `Imported.warnings: Vec<String>`; messages start with `line N:` where known.

Known unsupported (reported): node names or edges built in loops/comprehensions/non-literals,
`add_edge` with non-literal names, builders created dynamically, subgraph internals.

## 5. Export (`src/export.rs`)

`export::plan(graph, workflow_name, cwd) -> Plan { path, code, note }` decides everything:

* **No provenance** (graph built in the UI): `langgraph_python` generates a full module
  (`State(TypedDict)`, router defs, stub node functions, wiring, `app = graph.compile()`) in
  `<cwd>/<slug>.py`. Router function is named exactly the node's `ident`.
* **Imported graph**: `patch` edits the original source: all wiring statements are deleted except the
  last, which is replaced by the regenerated wiring; stubs for new nodes and routers are inserted at
  `defs_at` (before the builder code, so names exist). Only routers whose `rules` differ from
  `RouterSrc.rules` are rewritten (opaque routers whose rules reference the original function are kept
  and a `<ident>_relay` function is added). Existing nodes reuse the original `add_node` argument text.
  Unchanged `add_conditional_edges` calls keep their original "no path_map" form (`had_map`).
  The output file is always `<stem>.relay.py` next to the source; **the imported file is never
  written**.
* If `Provenance.blocker` is set (chained statement, calls in loops/ifs, wiring before the
  constructor), `append` keeps the file as is and appends `relay_graph` / `relay_app` (only for
  module-level plain-name builders); otherwise it falls back to `langgraph_python` and says so in
  `Plan.note`.
* `EdgeKind::Dynamic` edges are skipped; `Join` edges are grouped into `add_edge([..], to)`.
* Invariant: an untouched imported graph exports **byte-identically** (tests
  `untouched_graph_exports_identically`, `relays_own_export_round_trips`). Do not regress this.
* Known loss: comments located between the original wiring statements, and original constants
  (`CHECK`) are replaced by their string value in regenerated statements.

## 6. Running, debugging and verifying

```bash
cargo run --release -- fixtures/command_routing.py     # open a file at startup
cargo run -- --dump fixtures/react_agent.py            # print nodes/edges the importer found
cargo run -- --export fixtures/react_agent.py          # print the code Export would write (path on stderr)
cargo test
cargo clippy --all-targets
python -m venv .venv && .venv/bin/pip install langgraph
.venv/bin/python tools/check_langgraph.py              # needs `cargo build` first
```

`--dump` output is tab separated: `name`, `node <ident> <kind>`, `edge <from> <to> <static|join|dynamic|conditional>`
(routers are flattened to `source -> destination`), `warn <message>`.

Visual verification without a display (Linux): run under `Xvfb` with `LIBGL_ALWAYS_SOFTWARE=1`,
take a screenshot with ImageMagick `import -window root out.png`, and simulate input with
python-xlib's XTEST extension (`Xlib.ext.xtest.fake_input`; wheel = buttons 4/5). Screens are 1440x920.

When you add an importer feature: add a fixture in `fixtures/`, an `include_str!` test in
`importer.rs`, and confirm with `tools/check_langgraph.py` that real LangGraph agrees.

Running: `runview::start_run` validates (`issues()`), writes the module (temp dir for graphs built here,
next to the source for imported ones) and spawns the runner. The runner protocol (events `start`, `update`,
`interrupt`, `breakpoint`, `done`, `error`; replies as one line on stdin) is documented at the top of
`tools/relay_runner.py`. `--mock` replaces `init_chat_model` with an offline fake: an LLM router picks its
first route. Never run workflow code inside the editor process.

Run details: `relay_runner.py` always attaches a small callback handler (`make_tracer`) that emits `node_start`,
`node_end`, `node_error`, `llm_start/end/error` and `tool_start/end/error` events (format at the top of the
script). Work is attributed to the **top-level** node it ran in (also for agents that run an inner graph).
`RunState::apply_event` (runview.rs) turns them into `NodeRun::Running/Failed`, `activity` (what a running node is
doing, shown as a pill under the node on the canvas), `node_stats` (time, calls, tokens) and log lines
(`LineKind::Node/Llm/Tool`, with `at` = seconds since start). The tracer adds `system` / `user` (all system and human messages
before the first AI / tool message) to the **first** `llm_start` of a node execution (`Tracer.prompted`, reset by `node_start`: later calls resend the same text);
`apply_event` turns them into one `LineKind::Prompt` line (`detail` = system, `body` = user) before that call's turn, so it replays from saved runs and is scrubbed like everything else. The log is **grouped**: `RunState::groups` has one
`LogGroup` per node execution (a loop gives several) plus the "Run started" block; a `RunLine` points to its group
with `group`, the `Node` line is the header's position. Finished groups are folded by default, running / paused /
failed ones open, the user's click wins (`LogGroup::open`). Rendering rule learned the hard way: **a `Frame` inherits
the layout of the ui it is shown in**, so a frame inside `horizontal` lays its title, body and time out in one row;
`runlog::child_row` builds a vertical child ui of fixed width instead and paints tag and time at computed positions.
`runlog::tests` check this by reading the text positions of a rendered frame.
Inside a node execution the log shows **turns** (`runturn::build`): one row per model call plus the tool calls after it
(number, model time, tokens, tool, one-line input, outcome, time). A click opens the turn's lines (`child_row`); a turn with a
failed call is open by default and never folds away; when a node ran more than `FOLD_ABOVE` turns all but the last
`KEEP_TURNS` fold into one "N earlier turns" row (`RunState::turns_all`, `turn_open` hold the user's choices; `fold_all`
resets them). `RunLine::call` (`CallInfo`) keeps duration, tokens and model / tool name as numbers: use it, never parse titles.
Everything from the runner goes through `RunState::ingest` (`scrub.rs`) before `apply_event`: **never log a secret**. `start_run` builds the
`Scrubber` from `scrub::secret_values(global, local)`; a new event field that can carry text needs no change (all strings and secret-named
fields are cleaned), a new *source* of text (a file, a new stream) must be passed through `RunState::scrub` too. It narrows leaks to what Relay
shows and stores; Langfuse traces come straight from the Python process.
**Run history** (`history.rs`, `runview.rs`): `start_run` opens a `Recorder` in `<project dir>/.relay/runs` (project dir as for `bash`: saved project, else
imported source, else, for an unsaved workflow, `<settings folder>/runs`; under `cfg!(test)` the last case saves nothing so tests never touch the
developer's settings folder). What is saved is what the UI was given **after the scrubber**: events (`ingest`), lines added with `RunState::note` (program
output, "You replied"), the intro block (`RunState::intro`, `set_intro_summary`) and the actions that change state (`resume`, `stop`, `process_exited`).
`RunState::replay` runs the same code over the file, so a saved run looks like the live one did (a file without an end replays as failed, "Interrupted").
Rules: a line the run shows must either come from an event or go through `note` / `intro`, otherwise it is missing from saved runs; a state change needs a
record kind (see the top of `history.rs`). `seal` writes `meta.json` when the run ends (also from `stop`); runs without it list as interrupted. `Open` in the
left pane's History replaces `App::run` with the replay (`keep_settings_of` carries the settings over, `viewing` marks it, `clear_view` ends it) and is refused
while a run is active. Compare keeps a `Summary` of the chosen run (`RunState::baseline`). The Timeline reads `groups` and the calls' `at` / `call.ms`;
the failed / waiting band is `runpanes::outcome_band` (a run the user stopped is not shown as a failure). The trace file (`trace_json`) has structure only,
never prompts or tool output. Tests: `runview::tests` (replay, secrets), `runreport::tests`, `history::tests`, `app::smoke_tests::a_run_is_saved_next_to_the_project_listed_opened_and_compared`.
Run tab figures: `RunState::tok` (`Tokens`: input, of which cached, output, of which reasoning; `llm_end` carries `cached_tokens` /
`reasoning_tokens` when the provider reports them), `history` (`CallPoint`), `model_ms` / `tool_ms`; `runlog::kpis` turns them into the tile strip
(no prices: they change too often to keep right). `RunState::note_call` counts similar tool calls per node (same tool and input apart from
digits and spacing, within the latest 8 calls): a hint at `LOOP_ALERT_AT` (4), and at `loop_stop` (the Auto-stop option, saved in
`env::Prefs` with the Mock / Live choice) `stop_why` makes `poll` end the run. `runlog::alert` also reports a model call waiting far
longer than the average (`stalled_model_call`). `RunState::rail` lists the workflow's nodes with their state; `node_filter` limits the
log to one of them. **Responses API option** (Run tab -> Options, `RunState::responses_api`, remembered in `env::Prefs`): `start_run` adds `RELAY_OPENAI_RESPONSES=1`
to the spawn environment only (it is not one of the user's variables and stays out of the log's variable list); `relay_runner.py`
`install_responses_api` then wraps `init_chat_model` so OpenAI / Azure OpenAI models get `use_responses_api=True` unless the code sets it.
Live runs only; models built another way (`ChatOpenAI(...)` directly) are not touched, and generated code stays free of it.
**Pause and retry** (`relay_runner.py`, `runview.rs`): the runner streams LangGraph's `checkpoints` mode (a checkpointer is injected with `app.checkpointer = InMemorySaver()` when the graph has none; `RELAY_CHECKPOINTS=0` or a LangGraph without that mode turns it off, and the `start` event says `controls`). Stdin lines starting with U+001E are JSON control commands (`pause`, `resume{step}`, `retry{checkpoint, step, env}`); every other line is a reply (`Handle::reply` strips U+001E). A `Control` thread reads stdin so `pause` works while a node runs; the main thread holds *between* steps: at each new checkpoint with a `next` it emits `checkpoint` and, when held, `paused{next, state}` and waits for `resume`. `--step` starts held, `--serve` keeps the process alive after `done` / `error` and waits for `retry` (the app always passes `--serve`; the Rust tests that use `Handle::spawn` do not, so the process exits). A retry re-imports the module (`load_module`), gives the new graph the old checkpointer, emits `restart{state}` and streams `None` from the checkpoint's config (a fork; `get_state` always asks for the thread's newest checkpoint, not the forked one). Rust side: a `paused` event sets `RunState::paused` with status `Waiting` (so the band, reply box and status are the breakpoint ones), `pause_now` / `go_on` send the commands and write notes (`note` + `resume`, so saved runs replay them), `LogGroup::checkpoint` is the checkpoint announced for the node before its `node_start`, `RunState::retry_ok` (refreshed by `poll`) says the process is alive and the run ended without Stop. `App::retry_from` writes the module again, builds a *new* `RunState` (settings, scrubber rebuilt, the handle moved over), starts a new `Recorder` and sends `retry`; `write_module`, `run_env` and `open_recorder` are shared with `start_run`. A retry shows only what ran from the checkpoint on; the earlier steps are in the run it continued (History / Compare). Never persist checkpoints to disk: they hold raw state that the scrubber has not seen. `Handle::spawn_with` takes extra runner flags; `script_path` writes the script atomically because tests and tabs start runners in parallel. Tests: `runner::tests` (real Python: pause, step, retry), `runview::tests`, `runlog::tests`, `app::smoke_tests::a_real_run_pauses_before_each_step_and_a_node_can_be_retried_afterwards`.
Tokens are always shown through `runlog::tokens` (`65.3k`, `1.7M`). The Node library and the inspector are drawn on the Graph tab only; on the
Run tab the status bar shows `status_line` (the tab row always shows `short_status`), on State & tools it shows neither Grid / Snap nor run status. `tool_start` / `tool_end` / `tool_error` carry the LangChain run `id`; `RunState::pending` queues each start under it (first-in-first-out per node and tool when an older runner sends none), so parallel calls to one tool keep their own input. All detail events are optional: an older runner or
a missing field changes nothing. Add new event kinds there, with a test feeding JSON lines to `apply_event`.

Tracing: `relay_runner.py` adds `langfuse.langchain.CallbackHandler` to the run `config["callbacks"]` when both
`LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` are in the environment (`RELAY_LANGFUSE=0` disables it), and calls
`get_client().flush()` after the last event (the process is short-lived). It degrades to a stderr message if the
package is missing, never to a failed run. The same rule lives in `env::tracing` (UI status line in State & tools
-> Observability and the Run tab): keep the two in step. The tests use a fake `langfuse` package on PYTHONPATH.
Generated/exported code is deliberately free of Langfuse code.

### Testing rules of thumb

* Tests live next to the code (`#[cfg(test)] mod tests`). `importer.rs` tests double as end-to-end
  tests (import -> edit -> export -> re-import).
* Router/edit scenarios build a graph from a fixture, mutate through the `Graph` API, call
  `export::patch`, and assert on the text **and** re-import it.
* Never fix an importer bug by special-casing a fixture; generalise the parser behaviour.

## 7. UI conventions and egui 0.38 gotchas

* Layout constants are in `app.rs`: `TOPBAR_H=64`, `TABS_H=54`, `STATUS_H=34`, `LIBRARY_W=248`,
  `INSPECTOR_W=306`, `GRID=16`. Regions are positioned from the Figma coordinates; keep pixel values
  from the design unless the task says otherwise (colours/radii/fonts come from `theme.rs`).
* Panels are drawn with `Painter` calls at computed rects, with `button(ui, rect, id)` (in `app.rs`) for
  hit areas. Use `ui.scope_id().with(..)` for widget ids, `Id::unique(..)` for stable global ids.
* The canvas works in "world" coordinates; `to_screen = origin + w * zoom`, `origin = canvas.min + pan`.
  `App::pending_fit = Some(max_zoom)` requests a one-shot fit-to-view on the next canvas frame
  (used after import).
* Edges: `elbow` for downward connections, `back_edge` + `rounded` for edges that point up (loops go
  out of the bottom, around the right side, into the target's top). Dynamic edges use
  `Shape::dashed_line`.
* The inspector rules section is drawn in a clipped child `Ui` and scrolled by `App::insp_scroll`.
  `MAX_RULES` (inspector.rs) is 8.
* `App.unsaved` becomes true on edits (`mark_dirty`, node drags) and is cleared by import/export; it
  triggers the "Replace the current graph?" modal on import. `last_edit` only drives the fake
  autosave label.
* API specifics of egui 0.38 that differ from older tutorials: `App::ui(&mut self, ui, frame)`;
  `TextEdit::frame(egui::Frame::NONE)`; `ui.scope_id()` instead of `ui.id()`; `Id::unique` instead of
  `Id::new` (but `LayerId::new` is still right); `Panel` replaced `SidePanel`; `.align()` replaced
  `.vertical_align()`; `ctx.global_style()` / `set_global_style`; `DroppedFile::path()` is a method;
  `Shape::dashed_line(&pts, stroke, dash, gap) -> Vec<Shape>`; `Shadow { offset: [i8;2], blur: u8, .. }`.
  When unsure, read the source in `~/.cargo/registry/src/*/egui-0.38.1/`.

## 8. Known gaps / backlog

* Icons and fonts are stand-ins (painter-drawn icons, egui bundled fonts with weight approximated by
  overdraw). The Figma SVGs and Inter / IBM Plex Mono could not be downloaded (network allowlist). To
  fix: put assets into `assets/`, add `egui_extras` with the `svg` feature, replace `icons::paint`.
* "Top to bottom" orientation is display only.
* Importer: edges added in `for` loops, f-string node names, and dynamically built graphs are skipped
  with a warning. Possible enhancement: expand `for x in (literal, ...)` loops.
* Export comments between wiring statements are dropped; constants become strings.
* The old "Run history" tab is now "Run": it shows the current/last run only (no persisted history).
  Document tabs cannot be reordered by dragging, and closing the window does not prompt about unsaved tabs.
  No undo/redo. See `docs/LANGGRAPH_CAPABILITIES.md` section 3 for the roadmap (Send, Command authoring, subgraphs,
  structured output, middleware, durable checkpointers).
* UI changes are covered by headless smoke tests (`app::smoke_tests`); layout has not been compared pixel-wise.
* Only the macOS/Linux build of `rfd` has been compiled in CI-like conditions here; Windows is untested.

## 9. Working agreements for agents

* Keep the app dependency-light: do not add a Python-parsing or serialization crate without a strong reason.
* Keep `unsafe` out. No `unwrap()` on user-derived data (file contents, source positions); the importer
  and exporter must degrade with a warning or an `Err`, never panic.
* Never write to an imported source file. Generated output goes to `<stem>.relay.py`.
* Do not delete or rename fixtures; add new ones. `fixtures/support_ticket_triage.py` is the format
  Relay's own exporter produced earlier and guards backwards compatibility.
* Do not commit `target/`, `*.relay.py` or archives (see `.gitignore`).
* Settings that a user may want to tune are environment variables set in the workflow's Environment table, not
  hardcoded defaults in the runner or generated code (design rule in section 3, Environment).
* Keep commit messages and README up to date when behaviour changes; update this file when you
  change module responsibilities, invariants or commands.
