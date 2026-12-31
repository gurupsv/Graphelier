# Plan: workflow project folders and a standalone runner

Status: decisions in section 9 are settled (2026-12-20). **All five phases are implemented** (`runview::write_module`, `src/ci.rs`, `src/folder.rs`, `src/projectdir.rs`, `schemas/graphelier.workflow.schema.json`, `src/runtime.rs`, `tools/graphelier_run.py`, `graphlr --export-project / --validate-project / --export <dir>`); nothing is open except the unchecked items listed under phase 5.

## 1. Goal

1. **Export** a workflow built in Graphelier as a self-contained folder that runs anywhere Python runs (GitHub Actions, cron, a laptop) without Graphelier installed.
2. The exported folder is **the project**: edit it by hand or in an editor, commit it, and **reopen it in Graphelier** to keep editing visually. There is one source of truth, not an export that drifts from a project file.
3. **New workflow** asks where to create it, so a workflow has a home folder from the first minute.
4. The workflow is **data** (a definition file plus the text files it references). A small, generic runner reads that definition and runs it.

## 2. What exists today (findings that shape the design)

| Fact | Where | Consequence |
| --- | --- | --- |
| A Graphelier-authored workflow is already saved as one JSON file, `*.graphelier.json` (format `graphelier-workflow` v1). It is the source of truth for such graphs. | `src/project.rs` | The definition format exists; it needs to become hand-editable and runner-readable, not invented. |
| That file is not hand-editable: `dev_pipeline.relay.json` is 180 KB, of which ~170 KB is Python tool source and prompts inside escaped JSON strings (`run_shell` alone is 26 KB; prompts total 43 KB). X/Y canvas positions are mixed in with logic. | `workflows/dev_pipeline.relay.json` | PR diffs are unreadable and every canvas drag changes the file. Text must move to real files; layout must be separate. |
| Python is produced by Rust codegen (`nodegen.rs`, `export.rs::langgraph_python`), written to a temp file on every Run, then executed by `tools/graphelier_runner.py`. | `runview.rs::write_module`, `runner.rs` | The only complete description of node behaviour is Rust string templates. A Python runner must reproduce the same behaviour (see §6, parity). |
| Generated code is deliberately free of Graphelier and Langfuse code and reads configuration only from `os.environ`. | `AGENTS.md` §3, `nodegen.rs` | Keep: the runner must also take every tunable from the environment, no hard-coded defaults. |
| `graphelier_runner.py` is built for the GUI: JSON events on stdout, human replies and pause/retry commands on stdin, `--serve` keeps the process alive. | `tools/graphelier_runner.py` | CI needs a different front end: no stdin, exit codes, readable log, job summary, result file. The event stream and tracer can be reused. |
| Secrets are never written to project files, exported Python or logs; `.env.example` generation exists (`env::example_file`). | `src/env.rs`, `scrub.rs` | In CI secrets arrive as environment variables from the CI secret store. The folder lists names only. |
| Imported graphs (from `.py`) carry `Provenance` and no function bodies; Save says "structure only". | `app.rs::save_project` | They cannot become a runner folder; their code already is Python. Scope: **Graphelier-authored workflows only** (section 9, decision 4). |
| Run history is already written to `<project dir>/.graphelier/runs`, `GRAPHLR_PROJECT_DIR` defaults to the project dir. | `runview.rs::project_dir`, `history.rs` | A workflow folder fits this model with no change: the folder is the project dir. |
| Dependencies are Rust-hand-written parsers on purpose (no serde, no YAML crate). The Python side has PyYAML for free (`langchain-core` depends on it). | `Cargo.toml`, AGENTS.md §9 | Reading YAML in Rust would need a new parser or crate; JSON does not. |
| LangGraph's own deploy format is `langgraph.json` (`dependencies`, `graphs: {id: "./file.py:var"}`, `env`). | [LangGraph application structure](https://docs.langchain.com/oss/python/langgraph/application-structure) | Optional compatibility: emit a `langgraph.json` pointing at a thin `graph.py` that builds the graph from the manifest, so `langgraph dev` / LangGraph Platform work too. |

## 3. Options considered

**A. Export a generated `workflow.py`, keep the JSON beside it (cheapest).** Runs in CI today. But editing the JSON by hand does nothing until Graphelier regenerates the Python, and editing the Python cannot flow back. Two sources of truth. Rejected for goal 2.

**B. Definition-driven runner (recommended).** The folder holds the definition (JSON) plus `prompts/`, `nodes/`, `tools/` files. One Python file, `graphelier_run.py`, builds the `StateGraph` from the definition at start-up and runs it. Hand edits take effect on the next run; Graphelier reads the same files. This is what you proposed. Cost: node semantics now exist twice (Rust codegen, Python runtime). Mitigated by parity tests and by phase 5 (the app's own Run uses the runtime too, leaving codegen only for "export plain LangGraph").

**C. Runner generates Python, then imports it.** Needs a Python port of all of `nodegen.rs`. Same duplication as B with more indirection. Rejected.

**Format: JSON now, YAML later if wanted.** Hand-editing pain comes from multi-line strings, and externalising them to `.md` / `.py` files solves that better than YAML block scalars (real syntax highlighting, linters, git blame). So the definition stays JSON, which Rust already parses. The Python runtime can accept `.yaml` too in one line (`yaml.safe_load`), but Graphelier would not open it until it gets a YAML reader (open decision 1).

## 4. Project folder format ("graphelier-project" v2)

```
my-workflow/
  graphelier.workflow.json        definition: settings, state, env names, tools list, nodes, edges (no x/y)
  graphelier.layout.json          canvas positions only {"<node ident>": [x, y]}; the runner never reads it
  graphelier.workflow.schema.json JSON Schema, so editors validate and autocomplete hand edits
  prompts/
    preflight.system.md      one file per non-empty text field: <ident>.system.md, <ident>.prompt.md,
    preflight.prompt.md      <ident>.router.md (LLM router), <ident>.question.md (human node)
  nodes/
    set_outcome.py           body of each Tool node
  tools/
    run_shell.py             body of each workflow tool; signature, description, returns stay in the definition
  runner/
    graphelier_run.py             the runtime, vendored, version-stamped (header + "runtime" in the definition)
    requirements.txt         langgraph, langchain, provider packages for the models in use
  .github/workflows/<slug>.yml   optional, see §7 (only if the folder is inside a git repo)
  .env.example               names only (exists: env::example_file)
  .gitignore                 .env, .graphelier/
  README.md                  how to run, edit and open in Graphelier
```

Definition sketch (a text field is either an inline string or `{"file": "prompts/x.md"}`; a loader accepts both, the writer always produces the file form for anything multi-line):

```json
{
  "format": "graphelier-project", "version": 2, "runtime": "1.0",
  "name": "Dev pipeline",
  "settings": {"checkpointer": false, "recursion_limit": 60, "default_model": "$LLM_MODEL|anthropic:claude-sonnet-5-5"},
  "env": [{"name": "LLM_MODEL", "value": "", "secret": false}],
  "state": [{"name": "request", "type": "str"}],
  "tools": [{"name": "read_file", "description": "...", "params": "path: str", "returns": "str", "code": {"file": "tools/read_file.py"}}],
  "nodes": [{"ident": "preflight", "kind": "agent", "name": "Preflight",
             "cfg": {"model": "", "system_prompt": {"file": "prompts/preflight.system.md"}, "tools": ["read_file"], "output_key": "preflight_report"}}],
  "edges": [{"from": "start", "to": "preflight"}, {"from": "route", "port": 0, "to": "developer"}]
}
```

Details that matter:

- **Nodes are addressed by `ident`, not the numeric id.** Ids are an in-app detail (`Provenance` and canvas refs use them); hand-written edges must be readable. The loader assigns ids at load time. `start` / `end` are reserved names. Edge `kind` (`static` default, `join`, `dynamic`) and `port` (rule index) stay.
- **Deterministic output.** Fixed key order, trailing newline, files written only when content changed, text files normalised to LF. A canvas drag changes only `graphelier.layout.json`.
- **Secrets never appear** (existing rule): the definition lists names; values come from the environment.
- **Backward compatibility.** `from_json` for v1 stays; opening a v1 file offers "Convert to project folder…". Add a CLI `graphlr --export-project in.graphelier.json out_dir` for scripts and for migrating `workflows/dev_pipeline.relay.json`.
- **Validation without Graphelier.** `python runner/graphelier_run.py validate` checks the schema, unknown idents, missing files, unreachable nodes, routes without a default, tools referenced but not defined, missing env names. It reuses the rules of `Graph::issues()` (port them; the status-bar list is the spec).

## 5. The runner (`runner/graphelier_run.py`)

One file, standard library plus `langgraph` / `langchain` (and `pyyaml` only if YAML is supported). Source of truth in this repo: `tools/graphelier_run.py`, embedded into the binary with `include_str!` exactly like `graphelier_runner.py` today and stamped with a runtime version.

```
python runner/graphelier_run.py run graphelier.workflow.json [--input '{"request": "..."}' | --input-file in.json]
                               [--set key=value ...] [--mock] [--recursion-limit N]
                               [--human fail|default|file:answers.json] [--output result.json]
                               [--events events.jsonl] [--timeout SECONDS] [--quiet]
python runner/graphelier_run.py validate | graph [--format mermaid|json] | schema
```

Behaviour:

- **Build**: parse the definition, resolve file references, `exec` the node / tool bodies into a namespace with the same imports as the generated code, build `StateGraph(State)`, add nodes (with `RetryPolicy` when `retry > 0`), edges, joins, routers, `interrupt_before/after`, checkpointer, compile. Tool and node bodies are compiled with their real file path and a line offset, so a traceback points at `tools/read_file.py:12`, not at generated text.
- **Node semantics to port** (each backed by a Rust test that exists today): agent (`create_agent`, `{state.key}` templating `_fmt`, `context_keys` sections `_sections`, history, tool list, `ContextEditingMiddleware` for `keep_tool_results`), tool node, update-state expressions (`state.key` → `state["key"]`), human (`interrupt`), merge, rule routers and LLM routers (default route last), model references `$VAR|fallback`, `_llm_options` (`LLM_TIMEOUT`, `LLM_MAX_RETRIES`), built-in `bash` / `codegraph`, the `GRAPHLR_PROJECT_DIR` default (the folder containing the definition, not the process cwd).
- **Environment only**: no defaults injected. Unset model variable without a fallback is a clear error naming the variable.
- **CI behaviour**: human nodes cannot wait on stdin. Policy `--human fail` (default: exit code 3 with the question printed), `file:` (answers keyed by node ident / answer key), or `default` (empty). Breakpoints (`pause_before/after`) are ignored with a warning in CI mode, since there is nobody to continue.
- **Output**: human-readable log on stderr (node start / end, model and tool one-liners, tokens, secrets scrubbed using the same rules as `scrub.rs`), final state to `--output` or stdout, `GITHUB_STEP_SUMMARY` appended when set (nodes run, time, tokens, final state excerpt; the 1 MiB limit is respected, see [job summaries](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands)), `::error::` annotations on failure. Exit codes: 0 ok, 1 workflow error, 2 bad definition / usage, 3 human input needed, 4 timeout.
- **Reuse**: the tracer, mock model, Langfuse handler and Responses-API wrapper from `graphelier_runner.py` move into a shared section of `graphelier_run.py`; `graphelier_runner.py` keeps its GUI protocol and imports nothing new. (Open question: merge both into one file with two front ends, which is cleaner but makes the runner embedded in the app larger. Recommended: one file, `--protocol gui|cli`.)
- **Trust model**: the definition contains code that is executed. That is the same trust as running a Python repo, and the README must say it. In CI do not give secrets to jobs triggered by pull requests from forks.

### Parity is the main risk

Two implementations of node behaviour will drift unless forced together:

1. `tools/check_authoring.py` already exports every `fixtures/*.relay.json` and `workflows/*.relay.json`, compiles them with real LangGraph and runs them with the mock model. Extend it: for each project also run `graphelier_run.py` on the exported folder with `--mock`, and compare **node execution order, final state and compiled graph edges** with the codegen run.
2. Add Rust tests (`runner::tests` style, real Python) for the folder round trip: project → folder → project is identical (graph equality, ignoring ids), and folder → hand edit → project shows the edit.
3. Phase 5 removes the problem for execution (see §8).

## 6. Editing loop in Graphelier

- **Open**: `Open` accepts a folder or a `graphelier.workflow.json`; drag-and-drop too. Document identity (`Doc.project_path`) becomes a `ProjectRef { File(path) | Folder(path) }`; `find_doc_by_path` compares the folder.
- **Save** on a folder project needs no dialog: write the definition, changed text files, layout. Files whose field is now empty are deleted only if Graphelier created them and they carry no edits (compare to the last content Graphelier wrote; otherwise leave and warn).
- **External edits**: keep a per-file hash from the last load/save. When the window regains focus (or every few seconds) re-check; if the folder changed on disk and the document has no unsaved edits, offer "Reload"; with unsaved edits show a conflict card (keep mine / take disk / open both as tabs). This is what makes "edit it in VS Code, see it in Graphelier" safe.
- **Runs** keep going through the existing path until phase 5. History goes to `<folder>/.graphelier/runs` as now.
- **Imported `.py` graphs**: unchanged. Their Export button keeps writing `<stem>.graphelier.py`.

## 7. UI changes

- **New workflow** opens a small dialog: Name, Location (folder picker, last location remembered in `env::Prefs`), "Create GitHub Actions workflow" checkbox (shown only when the location is inside a git repo), template (Blank / current sample). OK creates `<location>/<slug>/` with the minimum files and opens it as a folder project. "Decide later" keeps today's behaviour (in-memory tab, location asked on first Save / Export). Ctrl/Cmd+N opens the dialog.
- **Export** becomes a menu in the top bar (`chrome.rs`): *Runner project (folder)…* (choose a folder, write everything, offer "Reveal in Finder"), *Python module (.py)* (today's behaviour). For a workflow that already is a folder project, the first entry is *Update runner* (rewrite `runner/graphelier_run.py`, `requirements.txt`, workflow YAML when Graphelier created them and the user has not edited them; show a diff count otherwise).
- **Export result card** (reuse the toast/notes card): path, how to run locally (`python runner/graphelier_run.py run --mock`), which secrets to add in the repository settings (names from `env` and `Graph::missing_env`), and the CI file path.
- Status bar and tab title show the folder name; the Save tooltip shows the folder.

### GitHub Actions template (generated when asked, not required)

`.github/workflows/<slug>.yml` at the **repository root** (if the project folder is a subfolder, steps use `working-directory`):

- Triggers: `workflow_dispatch` with an `input` string, optional `schedule` (commented out), and `pull_request` for a **mock** job.
- Job `smoke` (no secrets): checkout, `actions/setup-python` with pip cache, `pip install -r runner/requirements.txt`, `validate`, `run --mock`. Safe on PRs from forks.
- Job `run` (manual / scheduled, uses the repository secrets for the names in `env` marked secret): same setup, `run --input "${{ inputs.input }}" --output result.json`, `actions/upload-artifact` for `result.json` and `.graphelier/runs`.
- The input is passed as an environment variable, never interpolated into the shell command (script-injection safe).

## 8. Phases

| # | Deliverable | Main files | Done when |
| --- | --- | --- | --- |
| 0 | Spec + decisions below; commit the current working tree first so the work starts from a clean base | this file | open decisions answered |
| 1 | **Folder format** (done): `projectdir.rs` (`to_files` / `from_files`, ident-addressed edges, deterministic writer, v1 loader kept), JSON Schema, `graphlr --export-project`, `graphlr --validate-project` | `project.rs`, new `projectdir.rs`, `main.rs`, `model.rs` (ident lookup) | `dev_pipeline` converts, re-imports to an equal graph, diff of an edit is one line; unit tests for key order, missing files, bad idents |
| 2 | **Runtime** (done): `tools/graphelier_run.py` (`run` / `validate` / `graph`), shared pieces extracted from `graphelier_runner.py`, exit codes, summary, human policy | `tools/`, `runner.rs` (embedding), `check_authoring.py` | parity check passes for every fixture and workflow, tracebacks show real file lines, `--mock` run has no network |
| 3 | **Folder in the app** (done): `ProjectRef`, Open/Save for folders, New workflow dialog, Export menu, Update runner, external-edit detection | `app.rs`, `docs.rs`, `chrome.rs`, `env.rs` (`Prefs`), smoke tests | create → build → save → edit a prompt file externally → reload shows it; unsaved-edit conflict card works |
| 4 | **CI + docs** (done, not yet run on GitHub): workflow template, `requirements.txt` derivation from providers in use, README and `docs/` page, `.env.example`, AGENTS.md update | `export.rs` or new `ci.rs`, docs | a throw-away GitHub repo runs the smoke job green and the manual job with a real key |
| 5 | **One execution path** (done, differently from this row: see below) (optional but recommended): the in-app Run for folder projects spawns `graphelier_run.py --protocol gui`, so what you test is what CI runs. Codegen stays only for "Python module (.py)" and imported graphs. | `runview.rs::write_module`, `runner.rs` | the full run/pause/retry test suite passes on the runtime |

Order matters: phase 2 can start as soon as the schema is frozen at the end of phase 1; phase 3 needs both.

Rough size, to set expectations: phase 1 about 700 lines of Rust plus tests, phase 2 about 700 lines of Python, phase 3 about 600 lines of Rust (mostly UI and the reload logic), phase 4 about 300 lines. Phase 5 is mostly deletion once parity holds.

## 9. Decisions (settled)

1. **Format:** JSON only in v1; YAML later if needed (the Python runtime may read it first, Graphelier would need a reader).
2. **Runtime delivery:** `graphelier_run.py` is vendored into each folder (`runner/graphelier_run.py`). Every change to it bumps its version (`RUNTIME_VERSION` in the file, `projectdir::RUNTIME` in Graphelier); a definition records the oldest runtime it works with (`"runtime"`), and the runtime refuses a newer one. "Update runner" refreshes the vendored copy.
3. **Tool files:** body-only (`tools/<name>.py`), signature, description and return type stay in the definition.
4. **Imported `.py` graphs:** out of scope (already Python). `to_files` refuses them with a clear message.
5. **Human-input nodes in CI:** fail by default (exit code 3, question printed); an answers file is the opt-in.
6. **`langgraph.json`:** generated behind a checkbox, off by default.

### One execution path, phase 5

- **How, differently from the row above:** `graphelier_runner.py` stays the GUI front end (events, pause / step / retry, stdin) and does not get a `--protocol gui` twin inside `graphelier_run.py`. Instead the in-app Run points it at a two-line module (`graphelier_app.py`) that builds the graph with `graphelier_run.build_app` from the definition of the workflow on screen, written as a project folder into the temp folder. Everything the runner already does (checkpoints, pause, step, retry, human replies, breakpoints, node badges, history) therefore works unchanged on the runtime's graph, and only the code that makes the graph moved. A fork inside the Python would have had two copies of the control loop.
- **Deleted:** the tracer, offline model, Responses-API switch and Langfuse hook of `graphelier_runner.py` (about 260 lines). `graphelier_runner.py` imports them from `graphelier_run.py`, which Graphelier writes next to it; the tracer there is the richer one (system / user prompts of the first model call), so CI's `--events` carry them too.
- **Which runtime:** always Graphelier's own copy (the module name `graphelier_run` is one per process); the run log says when the folder's `runner/graphelier_run.py` is another version or missing.
- **Codegen stays** for imported graphs, *Python module (.py)* export, and as a way out: `GRAPHLR_RUN_MODE=codegen`. The parity check (`tools/check_authoring.py`) keeps the two honest.
- **Definition `runtime` is 3** (it was 2): a folder saved by this Graphelier needs a runner of version 3, so older exported runners ask for *Update runner*.
- **Not done:** the runtime still reads `GRAPHLR_PROJECT_DIR` from the environment only; the generated module is not removed.

### CI and docs details fixed during phase 4

- **Written once.** README, `.env.example`, `.gitignore`, the workflow YAML and `langgraph.json` are written only when missing; Graphelier never rewrites or deletes them (the user edits them). To regenerate one, delete it and use Export (workflow, langgraph.json) or create the folder again. `.env.example` can therefore go stale when variables change; this is the price of never overwriting.
- **New dialog options:** *GitHub Actions workflow* (default on, with the path it will write shown) and *langgraph.json* (default off, as decided). **Export** on a folder tab adds *Add GitHub Actions workflow* and *Add langgraph.json*.
- **Where the YAML goes:** `<repository root>/.github/workflows/<slug>.yml`, root = nearest parent with `.git`; with none, the project folder is taken as the root. A subfolder project gets `working-directory`, `paths` filter and prefixed cache / artifact paths.
- **Secrets and variables** (`ci::needs`): variables marked secret and the API key of each provider in use are secrets; model names taken from `$VAR` without a value and non-secret variables without a value are repository variables. What only the machine Graphelier runs on has does not count. A missing secret arrives as an empty string and fails `run` with the runner's "is not set" message.
- **Injection:** the form input reaches the shell only as `$WORKFLOW_INPUT`; a test fails when a `run:` line contains `${{`. `pull_request` runs only `smoke`, with `contents: read` and no secrets.
- **`langgraph.json`:** `dependencies: ["."]` (the project folder: a build copies only the dependency, and the definition and its files must come with it; see `docs/guide/projects.md`), `graphs: {slug: "./runner/graph.py:graph"}`, `env: ".env"`; `graph.py` builds the graph with `graphelier_run.build_app` and sets `checkpointer = None` (the server persists). A test builds the graph from it with real LangGraph; `langgraph dev` itself was not run (the CLI is not installed here).
- **Not verified:** the workflow has not run on GitHub; its YAML parses (PyYAML) and has the expected jobs. Action versions pinned: checkout v4, setup-python v5, upload-artifact v4.

### App details fixed during phase 3

- **`project_path` names the manifest** of a folder project, with `App::folder` beside it, instead of a new `ProjectRef` type: everything that already used `project_path` (run history, `GRAPHLR_PROJECT_DIR`, "already open" check) works unchanged.
- **New** opens a dialog (name, location, *Create project folder* / *Choose a folder later*). The folder is `<location>/<slug>`, must not exist or be empty, and gets the definition, layout and the runner. **Save** of a tab with no folder asks for one (an empty folder is used as it is, a non-empty one gets a subfolder); **Shift+Save** saves into another folder. Imported `.py` graphs and `.graphelier.json` tabs keep their old save.
- **Export** is a drop-down: *Runner project (folder)…* (or *Save and update runner in <folder>* and *Save a copy…* when the tab has a folder), *Python module (.py)*. Update replaces `graphelier_run.py` and writes `requirements.txt` only when missing (the user may have pinned versions); a differing file is reported in the toast. Opening a folder with an older or missing runner says so.
- **Outside edits:** polled once a second against the text of every file read or written (size and time first, then content, so a `touch` is ignored). Clean tab: reloads, keeps selection and view. Unsaved tab: modal with *Review changes…* / *Reload from disk* / *Keep my changes* (keep makes the next Save write this tab's version). *Review changes…* is a three-way comparison (`src/merge.rs`: baseline, this tab, disk) shown side by side per change: changes only one side made are taken from that side by default, changes both sides made differently are conflicts that must be chosen before *Apply*; Apply makes the combination the open workflow (unsaved when it differs from the disk) and Save writes it. A file that fails to parse is reported once and the open version stays. Save refuses while an outside edit is unanswered.
- **Not done on purpose:** the recent-location is kept for the session only (not in `Prefs`); background tabs are checked when they come to the front; drag-and-drop of a folder opens it; no file-system notify dependency (polling keeps the app dependency-light).

### Runtime details fixed during phase 2

- **The workflow file is a required argument** (`graphelier_run.py run|validate|graph graphelier.workflow.json`); there is no discovery. Every variable the workflow needs comes from the environment of the process that starts it and reaches the workflow's code through `os.environ`; a listed secret that is not set, or a missing model name or provider key, stops `run` / `validate` (except `--mock`); a listed non-secret without a value is a warning.
- **Runtime version 2** (every change of the file bumps `RUNTIME_VERSION`, and `projectdir::RUNTIME` with it).
- **One file**, `runner/graphelier_run.py`, stdlib only until it runs: `validate` and `graph` work without LangGraph installed. `run` needs `runner/requirements.txt` (written from the providers of the models in use).
- **Built-in tools** (`bash`, `codegraph`) an agent uses are written into the folder as ordinary tools (what "Customize…" makes), so the runtime has no built-ins of its own and the folder is reproducible when Graphelier later changes them. A reloaded workflow therefore lists them under tools.
- **Environment:** the process environment wins; non-secret values of the definition's `env` table fill in what is not set. `GRAPHLR_PROJECT_DIR` is not set by the runtime: the file tools work in the current folder, which in CI is the checkout. In `--mock` the runtime sets unset model variables to `mock:offline` (as Graphelier's Run does).
- **Human answers file:** `{"<node name>": answer}`, or keyed by the node's answer key, or `"*"` for any. `--human default` answers with an empty string. Pause before / after are ignored with a warning.
- **State:** the runtime infers undeclared state keys exactly like `Graph::all_state_fields` (so a prompt that mentions `{state.x}` just works) and starts a run from empty values of every key, then `--input-file`, `--input`, `--set`.
- **Output:** final state as JSON on stdout (or `--output`), log on stderr, `--events` writes the same JSON-line events as `graphelier_runner.py`, secrets are scrubbed from all of them, `GITHUB_STEP_SUMMARY` gets a table, `::error::` annotation on failure.
- **Tracebacks** point at the user's own files and lines (`nodes/x.py`, `tools/y.py`); `validate` finds syntax errors there without running anything.
- The tracer, mock model, Responses-API wrapper and Langfuse hook live only here: `graphelier_runner.py` imports them (phase 5).
- Parity: `tools/check_authoring.py` section 4 and `runtime::tests`.

### Format details fixed during phase 1 (these differ slightly from the sketch in section 4)

- Edges name nodes by **`ident`** for every node, including Start and End: there are no reserved names. Two Start / End nodes that share an ident get a `_2` suffix on save.
- `state` is an object (`{"request": "str"}`), not a list. `port` and `to_port` are written only when not 0, `kind` only when not `static`; a node's `cfg` holds only settings that differ from the default (a missing key reads as the default, so nothing is lost).
- Text fields: always a file for tool bodies (`tools/<name>.py`) and Tool-node code (`nodes/<ident>.py`); a file for any other text with a line break or over 100 characters (`prompts/<ident>.{system,prompt,router,question}.md`, `notes/<ident>.md`, `tools/<name>.description.md`, `description.md`). A text file is the value plus one trailing newline; reading drops exactly one, so every value round trips, CRLF is accepted.
- `graphelier.layout.json` holds `{ "nodes": { "<ident>": [x, y] } }`, rounded to whole pixels. A node missing from it (added by hand) is placed automatically; the others keep their place. The file is optional.
- `graphelier.workflow.schema.json` is written by Graphelier on every save and never read back; unknown settings in a hand-edited definition are reported as warnings, not dropped silently.
- Safety: file references must stay inside the folder (no `..`, absolute paths or links that lead out); `write_dir` removes only files that the previous load or save produced, never anything else.

## 10. Risks

- **Drift between codegen and runtime** until phase 5: handled by the parity check, which must be part of the definition of done in AGENTS.md.
- **Hand edits produce invalid definitions**: `validate`, the JSON Schema, and clear load errors in Graphelier's open-error modal (with file and line).
- **Executing definition code**: documented trust model; the `run_shell` / `bash` tools carry their existing policy; CI template avoids secrets on fork PRs.
- **LangGraph / LangChain version drift**: `requirements.txt` gets lower bounds from the versions the check scripts pass with (currently langgraph 1.2.x, langchain 1.5.x); record them in the runtime header and in `validate` output.
- **Windows**: path handling in the file layout (always `/` in the definition), line endings (LF), shell tools. Untested today, as for the rest of the app.
- **Concurrent edit of the folder** by Graphelier and an editor: covered by the hash-based reload / conflict card (§6).
