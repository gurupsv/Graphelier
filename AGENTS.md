# AGENTS.md

Guidance for coding agents (and humans) working on **Graphelier** (called Relay before), a native Rust desktop app that is a visual editor for
LangGraph (Python) workflows. It implements the Figma design *Graphelier · Agentic Workflow IDE* (file key
`u1BasMlWhDbQQ427a1qaA5`, node `2:2`, frame 1440×920) and can import and export LangGraph code.

This file holds what every change needs. The detail is in `docs/agents/`: **read the matching file before you change an
area** (see "Where the detail is"). `README.md` introduces the product; the user guides are in `docs/guide/` and `docs/reference/`.

## Quick facts

| | |
| --- | --- |
| Language / edition | Rust 2021 (binary crate `graphlr`, no library target) |
| UI | `eframe` / `egui` **0.38.1**, immediate mode, almost everything drawn with the `Painter` |
| Other dependencies | `rfd` 0.18 (native file dialogs), `fontique` 0.13 (finds installed fonts; the version eframe uses). Nothing else: the Python parser and JSON are hand written |
| Run | `cargo run --release` or `cargo run --release -- path/to/graph.py` |
| Test | `cargo test` (headless UI smoke tests; real Python runs when `langgraph` is installed, otherwise skipped silently) |
| Lint | `cargo clippy --all-targets` must print **zero** warnings |
| Headless | `graphlr --show-settings`, `--dump file.py`, `--export file.py\|dir`, `--export-project`, `--validate-project`, `--convert-project`, `--check-tools`, `--update-tools` |
| Release builds | `./build_production.sh [macos\|linux\|windows\|all]` -> `dist/` (`docs/building.md`) |
| CI | `.github/workflows/release.yml` builds macOS arm64 (zip and `.pkg`) and Windows x64 on a `v*` tag and publishes the release once `tests.yml` passes. `tests.yml` runs the checks below on every push to `main` and every pull request (Linux and macOS, not Windows) |

## Definition of done

* `cargo test` passes and `cargo clippy --all-targets` is clean.
* Import / export code changed: `python tools/check_langgraph.py` exits 0 (needs `pip install langgraph` and
  `cargo build`). It cannot load `fixtures/workflow_object.py`, which targets a custom framework: pass the other files
  explicitly.
* Code generation or `tools/graphelier_run.py` changed: `python tools/check_authoring.py` exits 0.
* Behaviour changed: update the page under `docs/guide/` or `docs/reference/`, and the file under `docs/agents/` that
  describes it. Change `README.md` only when the product summary, quick start, comparison or status changes: keep it short. A user-visible feature
  also gets its entry in `docs/USER_FEATURES.md` (the source for user documentation).

## Pending work

`PENDING_WORK.md` is the single list of open work. Anything you find or leave undone goes there after review (check it
is real and still open), with why, what and where; remove the entry when it is done.

## Hard rules

Secrets and files:
* **Never print `settings.json`**: it holds secrets. Use `graphlr --show-settings`.
* **Secret values never reach project files, exported Python, logs, history or toasts.** Everything from a run goes
  through `RunState::ingest` / `scrub`; a new source of text must too.
* Never write a project, library or history file with `std::fs::write`: use `src/safefs.rs`. Read every project, library
  or import file with `safefs::read_text`.
* **Never write to an imported source file.** Export writes `<stem>.graphelier.py`.
* Save never writes over an outside edit the user has not seen.

Running user code:
* Import never executes Python. Workflow code never runs inside the editor process.
* Graphelier's own runs never write LangGraph checkpoints to disk.
* A requirements file is untrusted input: packages are installed only on a click, with the list shown (`venv.rs`).

Code:
* Keep `unsafe` out. No `unwrap()` on user-derived data: the importer and exporter degrade with a warning or an `Err`,
  never panic. Unsupported input produces a warning, never a silent drop.
* An untouched imported graph exports **byte-identically** (a converted custom workflow class is the one exception).
* Node ids are never reused or renumbered.
* Changing a `Kind::label()` breaks round-tripping of previously exported files.
* Open graphs through `App::open_graph`, never by assigning `self.graph`. A new per-workflow field goes in `Doc`,
  `Doc::new`, `capture` and `install`.
* Keep the app dependency-light: no Python-parsing or serialization crate without a strong reason.

Configuration comes from the environment, never from hardcoded defaults. For every new knob:
1. It has an environment variable (`LLM_*` for models and agents, `GRAPHLR_<TOOL>_*` for tools).
2. Precedence: the node's setting, then the variable, then nothing (the provider's own default).
3. Only tool output budgets (`env_limit`) and the MCP time limit (`GRAPHLR_MCP_TIMEOUT`, 60 s) may have a fallback.
4. The generator and `tools/graphelier_run.py` follow the same rule with the same error text, with a test for both.
5. Make it findable: `env::PRESETS`, an inspector hint, the schema description, a row in `docs/reference/environment.md`.

Full rule: `docs/agents/model.md`, "Environment" / "Design rule".

## Change one, change both

| If you change | Also change |
| --- | --- |
| Node code in `nodegen.rs` / `export.rs`, or state inference in `model.rs` | the Python port in `tools/graphelier_run.py`; bump `RUNTIME_VERSION` and `projectdir::RUNTIME`, and `brand::Names::runtime` when old runners cannot run the definition |
| A Python helper written by `nodegen.rs` | the same text in `graphelier_run.py` |
| A validation rule in `model.rs` (`*_issues`) or `model::type_allowed` | `graphelier_run.py` (`*_problems`, `type_allowed`), same message text |
| A `Kind` or `NodeCfg` setting | `schemas/graphelier.workflow.schema.json`, `project.rs` / `projectdir.rs` |
| `Kind::label()` | `importer.rs` (`parse_marker`) |
| `mcp::problems` / literal-secret checks | `_literal_secret` / `_url_secret` / `_secret_arg` in `graphelier_run.py` |
| Which tools Package mode imports (`toolpkg::from_package`) | `graphelier_run.from_package` |
| A tool template (`tooltpl/`) | append a revision to `tooltpl::SHIPPED` (never edit a line); `tooltpl/check.py` |
| A file name, format or `GRAPHLR_*` lookup | go through `brand.rs`, which accepts both names; the same table in `graphelier_run.py` (`FORMATS`, `MANIFESTS`, `alias_env`) |
| A runner event | `RunState::apply_event` (`runview.rs`), the docstring of `graphelier_runner.py`, a test feeding the JSON line |
| A line or state change the run log shows | route it through an event, `note` or `intro`, or saved runs lose it |
| Observability / tracing rules | `env::tracing` and the runner / runtime |

## Where the detail is

| Before you change | Read |
| --- | --- |
| Graph model, node settings, routing, agents, code generation | [docs/agents/model.md](docs/agents/model.md) |
| Parser, importer, exporter, layout | [docs/agents/import-export.md](docs/agents/import-export.md) |
| Save / Open, project formats, tabs, file writing, merge, CI files | [docs/agents/projects.md](docs/agents/projects.md) |
| Environment variables, settings, profiles, Python interpreter | [docs/agents/settings.md](docs/agents/settings.md) |
| Agent tools, templates, tool library, team sharing, MCP | [docs/agents/tools.md](docs/agents/tools.md) |
| Runtime, runner, run log, history, pause / retry, debugging | [docs/agents/running.md](docs/agents/running.md) |
| Run viewer, Activity view, Langfuse | [docs/agents/run-viewer.md](docs/agents/run-viewer.md) |
| Anything on screen (egui 0.38 gotchas, layout constants) | [docs/agents/ui.md](docs/agents/ui.md) |
| What is missing or deliberately left out | [docs/agents/gaps.md](docs/agents/gaps.md) |

Other documents: `docs/guide/`, `docs/reference/environment.md` and `docs/building.md` (user guides), `docs/USER_FEATURES.md` (features from the user's side), `CHANGELOG.md` (release notes), `docs/LANGGRAPH_CAPABILITIES.md` (LangGraph vs. Graphelier), the design notes in `docs/*_DESIGN.md` and
`docs/EXPORT_RUNNER_PLAN.md`.

## File map

`src/doc_check.rs` fails when a source file is missing here.

| `src/` | What it is |
| --- | --- |
| `main.rs` | entry point, window options, CLI modes |
| `app.rs` | app state, frame layout, shortcuts, modals |
| `model.rs` | graph, nodes, edges, rules, validation |
| `nodegen.rs` | Python for nodes built in Graphelier |
| `pysrc.rs` | Python tokenizer and tolerant expression parser |
| `importer.rs` | LangGraph code -> graph |
| `layout.rs` | auto-layout |
| `route.rs` | edge routing around cards |
| `export.rs` | graph -> LangGraph Python (new module or patch) |
| `runtime.rs` | embeds the standalone runtime |
| `project.rs` | single-file `*.graphelier.json` (legacy) |
| `projectdir.rs` | project folder format |
| `folder.rs` | project folders in the app, Open / Export menus, disk watcher (folders and single files) |
| `convert.rs` | gives an old project folder the new file names (`--convert-project`, Export menu) |
| `examples.rs` | the built-in example workflows offered when the recent list is empty |
| `merge.rs` | three-way merge |
| `safefs.rs` | safe file reads and writes |
| `ci.rs` | files around a project (CI workflow, `.env.example`) |
| `json.rs` | JSON reader and writer |
| `env.rs` | environment variables |
| `config.rs` | settings file and profiles |
| `profiles.rs` | Profiles page |
| `settings_tab.rs` | Settings tab |
| `venv.rs` | Graphelier's Python environment |
| `interp.rs` | which Python a run uses |
| `mcp.rs` | MCP servers |
| `mcplist.rs` | "List tools" of an MCP server |
| `tooltpl.rs` | ready-made tool templates |
| `toollib.rs` | tool library |
| `toolpage.rs` | tool library page |
| `toolsync.rs` | updating linked tools in saved workflows |
| `toolpkg.rs` | the library as the `graphelier_tools` package |
| `toolparams.rs` | parameter rows of a tool |
| `share.rs` | team share file |
| `sharepage.rs` | Team sharing page |
| `runner.rs` | starts the Python runner |
| `runview.rs` | run state, events, start / stop / retry |
| `runlog.rs` | Run tab |
| `runchat.rs` | Run tab chat: request box, transcript, final output |
| `markdown.rs` | Markdown reader and painter for the final output |
| `runturn.rs` | model-call turns in the log |
| `runreport.rs` | timeline, comparison and trace data |
| `runpanes.rs` | timeline, compare and history panes |
| `history.rs` | run history on disk |
| `scrub.rs` | secret removal |
| `rundash/` | Run viewer: `mod`, `view`, `report`, `source`, `local`, `langfuse`, `exec`, `contract`, `activity`, `steps`, `palette` |
| `brand.rs` | old (Graphelier) and new (Graphelier) file names, formats and variable names; both are read, new files get the new ones |
| `canvas.rs` | canvas, edges, minimap, zoom |
| `library.rs` | node library panel |
| `inspector.rs` | node inspector |
| `chrome.rs` | top bar, tabs, run controls, status bar |
| `settings_view.rs` | State & tools tab |
| `docs.rs` | document tabs |
| `undo.rs` | undo / redo |
| `update.rs` | check for a new version, and the macOS installer download |
| `theme.rs` | colours and text helpers |
| `tints.rs` | the colour tables of the tints other than Violet |
| `fonts.rs` | the fonts of this computer: list, check, load |
| `fontpage.rs` | fonts and text rendering on the Appearance page |
| `appicon.rs` | app icon that follows the appearance: window, Dock, top bar (images from `assets/icon/make.py`) |
| `icons.rs` | painted icons |
| `ui_kit.rs` | form widgets |
| `highlight.rs` | colours for the Python shown in text fields |
| `select.rs` | multi-selection, copy / paste / duplicate, find node |
| `ui_tests.rs` | tests that click, drag and type in the whole window; layout checks |
| `doc_check.rs` | tests that keep this file and `docs/agents/` true and the old app name out of new text |

| Elsewhere | What it is |
| --- | --- |
| `build_production.sh` | release binaries and archives into `dist/` (notes below) |
| `src/tooltpl/` | Python bodies of the tool templates |
| `tools/graphelier_run.py` | standalone runtime shipped with every project |
| `tools/requirements.txt` | default Python packages for the app environment and every exported project |
| `tools/requirements-test.txt` | packages the tests need; a test without its package passes without running |
| `tools/graphelier_runner.py` | in-app run harness (JSON events) |
| `tools/graphelier_obs_langfuse.py` | Langfuse source of the Run viewer |
| `tools/check_langgraph.py`, `tools/check_authoring.py` | ground-truth checks against real LangGraph |
| `tools/check_updates.py` | lists locked crates with newer versions on crates.io, with changelog excerpts |
| `fixtures/` | sample workflows used by tests (do not delete or rename; add new ones) |
| `workflows/` | example workflows (`dev_pipeline.relay.json` is a test input) |
| `schemas/` | project schema, embedded by `projectdir.rs` |

Module dependencies have cycles (`model` <-> `nodegen`, `model` <-> `tooltpl`, `export` <-> `nodegen`), and `model`
uses `icons` and `theme`. Do not assume a module can be taken out on its own. Layers (an arrow means "uses"):
* Core: `pysrc`, `json` use no other module; `importer` -> `pysrc`, `model`, `layout`; `export` -> `model`,
  `importer`, `nodegen`, `toolpkg`, `env`, `json`.
* Project: `projectdir`, `project`, `folder` -> `projectdir`, `merge`, `ci`, `runtime`, `convert`; `docs`; `config` -> `env`.
* Run: `runview` -> `runner`, `runtime`, `scrub`, `history`, `interp`; `runlog`, `runpanes` -> `runview`,
  `runreport`, `runturn`.
* Settings and tools: `settings_tab`, `profiles`, `toolpage`, `toolparams` -> `config`, `toollib`, `tooltpl`,
  `toolpkg`, `toolsync`.
* Drawing: `canvas` -> `route` -> `model` (node ids only).
* UI: `main` -> `app` -> the panels -> `model`, `theme`, `icons`, `ui_kit`; `ui_kit`, `markdown` -> `highlight` -> `pysrc`, `theme`.

`build_production.sh` is bash 3.2 compatible, cross builds with `cargo-zigbuild` / `cargo-xwin`, and strips through
`CARGO_PROFILE_RELEASE_STRIP` (not `Cargo.toml`); macOS apps are stripped with `strip -x` and signed in `package_app`.

## Testing rules

* Tests live next to the code (`#[cfg(test)] mod tests`). `importer.rs` tests double as end-to-end tests
  (import -> edit -> export -> re-import).
* Tests that write files use a name of their own under `safefs::test_dir()`, never the temporary folder itself: that one
  folder per test process is removed when the process ends, also after a failure or Ctrl-C (not on Windows).
* Router / edit scenarios build a graph from a fixture, mutate it through the `Graph` API, call `export::patch`, and
  assert on the text **and** re-import it.
* Never fix an importer bug by special-casing a fixture; generalise the parser.
* An importer feature needs a fixture, an `include_str!` test and agreement from `check_langgraph.py`.
  `fixtures/support_ticket_triage.py` guards compatibility with Graphelier's earlier export format.

## Working agreements

* Do not commit `target/`, `*.graphelier.py`, `*.relay.py` or archives.
* Keep commit messages and the user guides up to date when behaviour changes. Update this file when you change module
  responsibilities, invariants or commands; keep it short and put detail in `docs/agents/`.
