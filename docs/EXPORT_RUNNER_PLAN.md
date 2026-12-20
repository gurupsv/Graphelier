# Plan: workflow project folders and a standalone runner

Status: proposal, nothing implemented. Written 2026-12-20 against the working tree (uncommitted changes included).

## 1. Goal

1. **Export** a workflow built in Relay as a self-contained folder that runs anywhere Python runs (GitHub Actions, cron, a laptop) without Relay installed.
2. The exported folder is **the project**: edit it by hand or in an editor, commit it, and **reopen it in Relay** to keep editing visually. There is one source of truth, not an export that drifts from a project file.
3. **New workflow** asks where to create it, so a workflow has a home folder from the first minute.
4. The workflow is **data** (a definition file plus the text files it references). A small, generic runner reads that definition and runs it.

## 2. What exists today (findings that shape the design)

| Fact | Where | Consequence |
| --- | --- | --- |
| A Relay-authored workflow is already saved as one JSON file, `*.relay.json` (format `relay-workflow` v1). It is the source of truth for such graphs. | `src/project.rs` | The definition format exists; it needs to become hand-editable and runner-readable, not invented. |
| That file is not hand-editable: `dev_pipeline.relay.json` is 180 KB, of which ~170 KB is Python tool source and prompts inside escaped JSON strings (`run_shell` alone is 26 KB; prompts total 43 KB). X/Y canvas positions are mixed in with logic. | `workflows/dev_pipeline.relay.json` | PR diffs are unreadable and every canvas drag changes the file. Text must move to real files; layout must be separate. |
| Python is produced by Rust codegen (`nodegen.rs`, `export.rs::langgraph_python`), written to a temp file on every Run, then executed by `tools/relay_runner.py`. | `runview.rs::write_module`, `runner.rs` | The only complete description of node behaviour is Rust string templates. A Python runner must reproduce the same behaviour (see §6, parity). |
| Generated code is deliberately free of Relay and Langfuse code and reads configuration only from `os.environ`. | `AGENTS.md` §3, `nodegen.rs` | Keep: the runner must also take every tunable from the environment, no hard-coded defaults. |
| `relay_runner.py` is built for the GUI: JSON events on stdout, human replies and pause/retry commands on stdin, `--serve` keeps the process alive. | `tools/relay_runner.py` | CI needs a different front end: no stdin, exit codes, readable log, job summary, result file. The event stream and tracer can be reused. |
| Secrets are never written to project files, exported Python or logs; `.env.example` generation exists (`env::example_file`). | `src/env.rs`, `scrub.rs` | In CI secrets arrive as environment variables from the CI secret store. The folder lists names only. |
| Imported graphs (from `.py`) carry `Provenance` and no function bodies; Save says "structure only". | `app.rs::save_project` | They cannot become a runner folder; their code already is Python. Scope: **Relay-authored workflows only** (section 9, decision 4). |
| Run history is already written to `<project dir>/.relay/runs`, `RELAY_PROJECT_DIR` defaults to the project dir. | `runview.rs::project_dir`, `history.rs` | A workflow folder fits this model with no change: the folder is the project dir. |
| Dependencies are Rust-hand-written parsers on purpose (no serde, no YAML crate). The Python side has PyYAML for free (`langchain-core` depends on it). | `Cargo.toml`, AGENTS.md §9 | Reading YAML in Rust would need a new parser or crate; JSON does not. |
| LangGraph's own deploy format is `langgraph.json` (`dependencies`, `graphs: {id: "./file.py:var"}`, `env`). | [LangGraph application structure](https://docs.langchain.com/oss/python/langgraph/application-structure) | Optional compatibility: emit a `langgraph.json` pointing at a thin `graph.py` that builds the graph from the manifest, so `langgraph dev` / LangGraph Platform work too. |

## 3. Options considered

**A. Export a generated `workflow.py`, keep the JSON beside it (cheapest).** Runs in CI today. But editing the JSON by hand does nothing until Relay regenerates the Python, and editing the Python cannot flow back. Two sources of truth. Rejected for goal 2.

**B. Definition-driven runner (recommended).** The folder holds the definition (JSON) plus `prompts/`, `nodes/`, `tools/` files. One Python file, `relay_run.py`, builds the `StateGraph` from the definition at start-up and runs it. Hand edits take effect on the next run; Relay reads the same files. This is what you proposed. Cost: node semantics now exist twice (Rust codegen, Python runtime). Mitigated by parity tests and by phase 5 (the app's own Run uses the runtime too, leaving codegen only for "export plain LangGraph").

**C. Runner generates Python, then imports it.** Needs a Python port of all of `nodegen.rs`. Same duplication as B with more indirection. Rejected.

**Format: JSON now, YAML later if wanted.** Hand-editing pain comes from multi-line strings, and externalising them to `.md` / `.py` files solves that better than YAML block scalars (real syntax highlighting, linters, git blame). So the definition stays JSON, which Rust already parses. The Python runtime can accept `.yaml` too in one line (`yaml.safe_load`), but Relay would not open it until it gets a YAML reader (open decision 1).

## 4. Project folder format ("relay-project" v2)

```
my-workflow/
  relay.workflow.json        definition: settings, state, env names, tools list, nodes, edges (no x/y)
  relay.layout.json          canvas positions only {"<node ident>": [x, y]}; the runner never reads it
  relay.workflow.schema.json JSON Schema, so editors validate and autocomplete hand edits
  prompts/
    preflight.system.md      one file per non-empty text field: <ident>.system.md, <ident>.prompt.md,
    preflight.prompt.md      <ident>.router.md (LLM router), <ident>.question.md (human node)
  nodes/
    set_outcome.py           body of each Tool node
  tools/
    run_shell.py             body of each workflow tool; signature, description, returns stay in the definition
  runner/
    relay_run.py             the runtime, vendored, version-stamped (header + "runtime" in the definition)
    requirements.txt         langgraph, langchain, provider packages for the models in use
  .github/workflows/<slug>.yml   optional, see §7 (only if the folder is inside a git repo)
  .env.example               names only (exists: env::example_file)
  .gitignore                 .env, .relay/
  README.md                  how to run, edit and open in Relay
```

Definition sketch (a text field is either an inline string or `{"file": "prompts/x.md"}`; a loader accepts both, the writer always produces the file form for anything multi-line):

```json
{
  "format": "relay-project", "version": 2, "runtime": "1.0",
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
- **Deterministic output.** Fixed key order, trailing newline, files written only when content changed, text files normalised to LF. A canvas drag changes only `relay.layout.json`.
- **Secrets never appear** (existing rule): the definition lists names; values come from the environment.
- **Backward compatibility.** `from_json` for v1 stays; opening a v1 file offers "Convert to project folder…". Add a CLI `relay --export-project in.relay.json out_dir` for scripts and for migrating `workflows/dev_pipeline.relay.json`.
- **Validation without Relay.** `python runner/relay_run.py validate` checks the schema, unknown idents, missing files, unreachable nodes, routes without a default, tools referenced but not defined, missing env names. It reuses the rules of `Graph::issues()` (port them; the status-bar list is the spec).

## 5. The runner (`runner/relay_run.py`)

One file, standard library plus `langgraph` / `langchain` (and `pyyaml` only if YAML is supported). Source of truth in this repo: `tools/relay_run.py`, embedded into the binary with `include_str!` exactly like `relay_runner.py` today and stamped with a runtime version.

```
python runner/relay_run.py run [--workflow relay.workflow.json] [--input '{"request": "..."}' | --input-file in.json]
                               [--set key=value ...] [--mock] [--recursion-limit N]
                               [--human fail|default|file:answers.json] [--output result.json]
                               [--events events.jsonl] [--timeout SECONDS] [--quiet]
python runner/relay_run.py validate | graph [--format mermaid|json] | schema
```

Behaviour:

- **Build**: parse the definition, resolve file references, `exec` the node / tool bodies into a namespace with the same imports as the generated code, build `StateGraph(State)`, add nodes (with `RetryPolicy` when `retry > 0`), edges, joins, routers, `interrupt_before/after`, checkpointer, compile. Tool and node bodies are compiled with their real file path and a line offset, so a traceback points at `tools/read_file.py:12`, not at generated text.
- **Node semantics to port** (each backed by a Rust test that exists today): agent (`create_agent`, `{state.key}` templating `_fmt`, `context_keys` sections `_sections`, history, tool list, `ContextEditingMiddleware` for `keep_tool_results`), tool node, update-state expressions (`state.key` → `state["key"]`), human (`interrupt`), merge, rule routers and LLM routers (default route last), model references `$VAR|fallback`, `_llm_options` (`LLM_TIMEOUT`, `LLM_MAX_RETRIES`), built-in `bash` / `codegraph`, the `RELAY_PROJECT_DIR` default (the folder containing the definition, not the process cwd).
- **Environment only**: no defaults injected. Unset model variable without a fallback is a clear error naming the variable.
- **CI behaviour**: human nodes cannot wait on stdin. Policy `--human fail` (default: exit code 3 with the question printed), `file:` (answers keyed by node ident / answer key), or `default` (empty). Breakpoints (`pause_before/after`) are ignored with a warning in CI mode, since there is nobody to continue.
- **Output**: human-readable log on stderr (node start / end, model and tool one-liners, tokens, secrets scrubbed using the same rules as `scrub.rs`), final state to `--output` or stdout, `GITHUB_STEP_SUMMARY` appended when set (nodes run, time, tokens, final state excerpt; the 1 MiB limit is respected, see [job summaries](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands)), `::error::` annotations on failure. Exit codes: 0 ok, 1 workflow error, 2 bad definition / usage, 3 human input needed, 4 timeout.
- **Reuse**: the tracer, mock model, Langfuse handler and Responses-API wrapper from `relay_runner.py` move into a shared section of `relay_run.py`; `relay_runner.py` keeps its GUI protocol and imports nothing new. (Open question: merge both into one file with two front ends, which is cleaner but makes the runner embedded in the app larger. Recommended: one file, `--protocol gui|cli`.)
- **Trust model**: the definition contains code that is executed. That is the same trust as running a Python repo, and the README must say it. In CI do not give secrets to jobs triggered by pull requests from forks.

### Parity is the main risk

Two implementations of node behaviour will drift unless forced together:

1. `tools/check_authoring.py` already exports every `fixtures/*.relay.json` and `workflows/*.relay.json`, compiles them with real LangGraph and runs them with the mock model. Extend it: for each project also run `relay_run.py` on the exported folder with `--mock`, and compare **node execution order, final state and compiled graph edges** with the codegen run.
2. Add Rust tests (`runner::tests` style, real Python) for the folder round trip: project → folder → project is identical (graph equality, ignoring ids), and folder → hand edit → project shows the edit.
3. Phase 5 removes the problem for execution (see §8).

## 6. Editing loop in Relay

- **Open**: `Open` accepts a folder or a `relay.workflow.json`; drag-and-drop too. Document identity (`Doc.project_path`) becomes a `ProjectRef { File(path) | Folder(path) }`; `find_doc_by_path` compares the folder.
- **Save** on a folder project needs no dialog: write the definition, changed text files, layout. Files whose field is now empty are deleted only if Relay created them and they carry no edits (compare to the last content Relay wrote; otherwise leave and warn).
- **External edits**: keep a per-file hash from the last load/save. When the window regains focus (or every few seconds) re-check; if the folder changed on disk and the document has no unsaved edits, offer "Reload"; with unsaved edits show a conflict card (keep mine / take disk / open both as tabs). This is what makes "edit it in VS Code, see it in Relay" safe.
- **Runs** keep going through the existing path until phase 5. History goes to `<folder>/.relay/runs` as now.
- **Imported `.py` graphs**: unchanged. Their Export button keeps writing `<stem>.relay.py`.

## 7. UI changes

- **New workflow** opens a small dialog: Name, Location (folder picker, last location remembered in `env::Prefs`), "Create GitHub Actions workflow" checkbox (shown only when the location is inside a git repo), template (Blank / current sample). OK creates `<location>/<slug>/` with the minimum files and opens it as a folder project. "Decide later" keeps today's behaviour (in-memory tab, location asked on first Save / Export). Ctrl/Cmd+N opens the dialog.
- **Export** becomes a menu in the top bar (`chrome.rs`): *Runner project (folder)…* (choose a folder, write everything, offer "Reveal in Finder"), *Python module (.py)* (today's behaviour). For a workflow that already is a folder project, the first entry is *Update runner* (rewrite `runner/relay_run.py`, `requirements.txt`, workflow YAML when Relay created them and the user has not edited them; show a diff count otherwise).
- **Export result card** (reuse the toast/notes card): path, how to run locally (`python runner/relay_run.py run --mock`), which secrets to add in the repository settings (names from `env` and `Graph::missing_env`), and the CI file path.
- Status bar and tab title show the folder name; the Save tooltip shows the folder.

### GitHub Actions template (generated when asked, not required)

`.github/workflows/<slug>.yml` at the **repository root** (if the project folder is a subfolder, steps use `working-directory`):

- Triggers: `workflow_dispatch` with an `input` string, optional `schedule` (commented out), and `pull_request` for a **mock** job.
- Job `smoke` (no secrets): checkout, `actions/setup-python` with pip cache, `pip install -r runner/requirements.txt`, `validate`, `run --mock`. Safe on PRs from forks.
- Job `run` (manual / scheduled, uses the repository secrets for the names in `env` marked secret): same setup, `run --input "${{ inputs.input }}" --output result.json`, `actions/upload-artifact` for `result.json` and `.relay/runs`.
- The input is passed as an environment variable, never interpolated into the shell command (script-injection safe).

## 8. Phases

| # | Deliverable | Main files | Done when |
| --- | --- | --- | --- |
| 0 | Spec + decisions below; commit the current working tree first so the work starts from a clean base | this file | open decisions answered |
| 1 | **Folder format**: `projectdir.rs` (`to_files` / `from_files`, ident-addressed edges, deterministic writer, v1 loader kept), JSON Schema, `relay --export-project`, `relay --validate-project` | `project.rs`, new `projectdir.rs`, `main.rs`, `model.rs` (ident lookup) | `dev_pipeline` converts, re-imports to an equal graph, diff of an edit is one line; unit tests for key order, missing files, bad idents |
| 2 | **Runtime**: `tools/relay_run.py` (`run` / `validate` / `graph`), shared pieces extracted from `relay_runner.py`, exit codes, summary, human policy | `tools/`, `runner.rs` (embedding), `check_authoring.py` | parity check passes for every fixture and workflow, tracebacks show real file lines, `--mock` run has no network |
| 3 | **Folder in the app**: `ProjectRef`, Open/Save for folders, New workflow dialog, Export menu, Update runner, external-edit detection | `app.rs`, `docs.rs`, `chrome.rs`, `env.rs` (`Prefs`), smoke tests | create → build → save → edit a prompt file externally → reload shows it; unsaved-edit conflict card works |
| 4 | **CI + docs**: workflow template, `requirements.txt` derivation from providers in use, README and `docs/` page, `.env.example`, AGENTS.md update | `export.rs` or new `ci.rs`, docs | a throw-away GitHub repo runs the smoke job green and the manual job with a real key |
| 5 | **One execution path** (optional but recommended): the in-app Run for folder projects spawns `relay_run.py --protocol gui`, so what you test is what CI runs. Codegen stays only for "Python module (.py)" and imported graphs. | `runview.rs::write_module`, `runner.rs` | the full run/pause/retry test suite passes on the runtime |

Order matters: phase 2 can start as soon as the schema is frozen at the end of phase 1; phase 3 needs both.

Rough size, to set expectations: phase 1 about 700 lines of Rust plus tests, phase 2 about 700 lines of Python, phase 3 about 600 lines of Rust (mostly UI and the reload logic), phase 4 about 300 lines. Phase 5 is mostly deletion once parity holds.

## 9. Open decisions (recommendation first)

1. **YAML?** Recommend JSON only in v1 (text lives in `.md` / `.py` files, so YAML's main benefit is gone and Relay stays dependency-free). Alternative: runtime reads YAML, Relay writes JSON, or add a small YAML-subset reader later.
2. **Vendor the runtime or publish a pip package?** Recommend vendoring (`runner/relay_run.py`, one file, stamped): zero install, reproducible, matches "independent". A package is a later option once the CLI is stable.
3. **Tool files: body only or full `def`?** Recommend body only in v1 (signature in the definition, like today's editor). Full `def` files lint better in an IDE but make Relay parse signatures back out of hand-edited Python.
4. **Imported graphs.** Recommend out of scope (they are already Python). If wanted later: "Convert to runner project" would need function bodies extracted into `nodes/*.py`, which the importer's `DefInfo` spans make possible but is its own project.
5. **Human-input nodes in CI.** Recommend fail by default with an answers file as the opt-in (§5). Alternative: a GitHub-issue-comment bridge, a much larger feature.
6. **`langgraph.json` compatibility file.** Recommend generating it (cheap, lets `langgraph dev` run the folder) behind a checkbox, off by default.

## 10. Risks

- **Drift between codegen and runtime** until phase 5: handled by the parity check, which must be part of the definition of done in AGENTS.md.
- **Hand edits produce invalid definitions**: `validate`, the JSON Schema, and clear load errors in Relay's open-error modal (with file and line).
- **Executing definition code**: documented trust model; the `run_shell` / `bash` tools carry their existing policy; CI template avoids secrets on fork PRs.
- **LangGraph / LangChain version drift**: `requirements.txt` gets lower bounds from the versions the check scripts pass with (currently langgraph 1.2.x, langchain 1.5.x); record them in the runtime header and in `validate` output.
- **Windows**: path handling in the file layout (always `/` in the definition), line endings (LF), shell tools. Untested today, as for the rest of the app.
- **Concurrent edit of the folder** by Relay and an editor: covered by the hash-based reload / conflict card (§6).
