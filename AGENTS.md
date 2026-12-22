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
| Test | `cargo test` (incl. headless UI smoke tests and a real Python run when `langgraph` is installed) |
| Lint | `cargo clippy --all-targets` must print **zero** warnings |
| Headless | `relay --show-settings` (settings without secret values; **never print `settings.json` itself**), `relay --dump file.py`, `relay --export file.py\|dir`, `--export-project`, `--validate-project`, `--check-tools`, `--update-tools` (see section 6) |
| Release builds | `./build_production.sh [macos\|linux\|windows\|all]` -> `dist/` (see README, "Production builds") |
| Ground-truth check | `python tools/check_langgraph.py` (needs `pip install langgraph`) |

Definition of done for any change: `cargo test` passes, `cargo clippy --all-targets` is clean, and,
if import/export code changed, `python tools/check_langgraph.py` exits 0 (it cannot load
`fixtures/workflow_object.py`, which targets a custom framework: pass the other files explicitly), and if code
generation or `tools/relay_run.py` changed, `python tools/check_authoring.py` exits 0 (it also checks that the standalone runtime agrees with the generated module).

## 2. Repository layout

```
Cargo.toml / Cargo.lock
build_production.sh    release binaries + archives for macOS / Linux / Windows into dist/ (bash 3.2 compatible; cross builds via cargo-zigbuild / cargo-xwin; stripping is set through
                       `CARGO_PROFILE_RELEASE_STRIP`, not Cargo.toml; macOS apps are stripped with `strip -x` and signed in `package_app`)
README.md              user documentation
AGENTS.md              this file
src/
  main.rs       entry point, window options, CLI modes (--dump, --export, --export-project, --validate-project, --show-settings, --check-tools / --update-tools, <file.py>)
  app.rs        App state, top-level frame layout, shortcuts, toast, unsaved-close and open-error modals,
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
                **Templates have versions**: `SHIPPED` lists `(name, revision, hash)` of every version Relay shipped (`toollib::hash` of description, params, returns, body). A tool added from the menu gets `origin { library: "relay:<name>", version, hash }` (`origin_of`); `adopt` links a copy that has no origin and matches a shipped version byte for byte when a workflow is opened (`project::from_json`, `projectdir::from_files`), so old workflows are recognised. **`tooltpl::refresh`** (called by `App::refresh_starter_tools` when `open_project` / `open_folder` open a workflow, not by the loaders or the CLI modes) replaces an untouched copy (hash equals `origin.hash`) whose template has a higher revision, keeps the copy's name, marks the tab unsaved and puts "name vA → vB" in the toast; edited, detached, library and newer-than-this-Relay copies are never touched. `toollib::source` resolves an origin id: `relay:` -> the template (`starter`), anything else -> the user's library, so the states (up to date / newer / edited / both / not found), Show changes, Update, Revert and Detach work for both. **Change a template (its description, params, return type, a `.py` file it includes, `prelude.py`, `cg.py`...) and `tooltpl::tests::the_shipped_table_matches_the_templates` fails until you append the next revision with the new hash to `SHIPPED`; never edit or delete an old line**
                `edit_file`, `write_file`, `run_shell`, plus the CodeGraph group (`CODE_LABELS`, `ToolDef::CODE_PRESETS`): `code_explore`, `code_search`, `code_node`, `code_calls`,
                `code_tests`. Python bodies in `tooltpl/*.py` (`prelude.py`, `finder.py`, `lock.py`, `writer.py` and `cg.py` are shared, each tool file ends in `def run():`, `TAIL` calls it
                and turns every failure into an `error: ...` text); `tooltpl/check.py` is the end-to-end test. See section 3, Project file tools
  project.rs    **legacy single-file** `*.relay.json` reader/writer (format v1). Still used by tabs opened from a single file, `--dump` / CLI and the fixture tests; Save / Open of a project use the folder format in `projectdir.rs` / `folder.rs` (see "Project formats" in section 3)
  ci.rs         (phase 3: `contract(g)` lists the variables a workflow needs from production, declared first then implied by its models; `check(..)` is the Production check against a profile; `env_lines` is the CI `env:` block) the files around a project folder: `readme`, `env_example`, `gitignore`, `workflow_yaml` (GitHub Actions: a `smoke` job with `--mock` and no secrets, a manual `run` job whose input goes through
                the `WORKFLOW_INPUT` environment variable and is never pasted into a `run:` line, secrets / variables from `needs(g)`; only a Python-name state key reaches the `run:` line, the folder path is YAML-quoted and refused when it holds `${{` (`safe_rel`), and actions are pinned to a commit SHA: update the SHA and its version comment together), `workflow_path` (repository root = nearest `.git`, else the folder),
                `langgraph_files` (`langgraph.json` + `runner/graph.py`, which builds the graph from the definition and drops the in-memory checkpointer). `Extras { ci, langgraph }`. All of them are
                written **only when missing** (`folder::write_missing`), never owned, never deleted
  folder.rs     project folders in the app (`App::folder`: `Folder { dir, baseline, owned }`, bound with `project_path` = the manifest, so `runview::project_dir` is the folder): New dialog
                (`NewDialog`, `create_project`: folder + blank workflow + runner), `open_folder`, `save_to_folder` / `write_folder`, `export_runner`, `update_runner` (writes `relay_run.py`, `requirements.txt`
                only when missing), the Open / Export drop-downs (`Menu`; Open also lists up to `RECENT_OPEN` = 10 workflows of `Config::projects` that still exist), and `watch_folder` (once a second, `App::ui`): compares the baseline (text of every file as last read or written) with
                the disk; a clean tab reloads (`adopt`), a tab with unsaved changes sets `App::external` and the modal offers Reload from disk / Keep my changes; **Review changes…** in that modal opens the comparison (`App::open_merge`, `Folder::merge`, `merge_dialog` / `hunk_ui`): every change between this tab's files (`to_files`, schema left out) and the disk, side by side, with the side to keep per change (conflicts must be chosen first); **Apply** (`apply_merge`) re-reads the disk (changed again: the comparison is rebuilt, nothing applied), loads the combined files with `from_files` (a combination that does not load keeps the dialog open with the reason), makes them the open workflow with the disk as the new baseline, and leaves it unsaved when it differs from the disk (Save writes it); a file that does not parse is reported once and the open
                version stays; **Save never writes over an unseen outside edit**. Only files in `owned` are ever deleted. Imported (`provenance`) graphs and tabs opened from a single `.relay.json` still save as that file
  projectdir.rs project folder (`relay-project` v2; a `{"file": ..}` reference may only point into `prompts/` `notes/` `nodes/` `tools/` or `description.md`, nothing hidden, no key files (`check_ref`, same rule in `relay_run.py`); `owned_of` = only the files Relay itself would write are ever deleted by a Save, a file a manifest merely refers to under another name is read but never owned): `to_files` / `from_files` (pure, map of relative path -> text), `read_dir` / `write_dir`, `problems`. Definition `relay.workflow.json`
                (nodes addressed by ident), `relay.layout.json` (positions only), text in `prompts/` `notes/` `nodes/` `tools/` files, schema `schemas/relay.workflow.schema.json`
                (embedded; `projectdir::tests::the_schema_knows_every_kind_and_setting` fails when a node kind or `NodeCfg` setting is added without it). Imported graphs are refused.
                CLI: `relay --export-project in.relay.json out_dir`, `relay --validate-project dir`, `relay --export dir`. Plan and decisions: `docs/EXPORT_RUNNER_PLAN.md`
  safefs.rs     safe writes for everything saved next to files Relay does not control: `write_atomic` (random temp name, `create_new`, rename; replaces a link instead of writing through it), `write_new`, `private_dir` / `private_dir_no_link` / `create_private` (0700 / 0600: settings, run history), `runtime_dir` (the one place for temp files Python runs: `relay-<random>` under the temp folder, created 0700 by this process, re-checked at every use, removed on close; **never use a fixed name under `temp_dir()`**), `read_text` (regular files only, 16 MB: **read every project, library or import file through it**), `contained` / `create_parents_in` / `remove_in` (a folder link inside a project is used only while it still leads inside it). `projectdir::write_dir`, `toollib::put`, `toolsync::update`, `config::save_to` / `write_private`, `history::Recorder`, `folder::write_ci`, `share::write`, single-file Save, code export and trace export go through it: **never write a project, library or history file with `std::fs::write` directly**
  merge.rs      three-way merge of a project folder (pure text, no UI): `Merge::new(baseline, mine, theirs)` splits every differing file into diff3 chunks; a `Hunk` is `OnlyMine` / `OnlyTheirs` (one side kept the baseline,
                its choice is made), `Same` (identical edit, hidden) or `Conflict` (no choice until the user makes it). `Merge::result` joins the chosen sides, `None` while a conflict is open; an empty file is a removed one
  env.rs        environment variables: `EnvVar` (name, value, secret, and the contract fields `description` / `optional`; saved in the project file, never a secret value), `merge`, `$VAR|fallback` model refs, tracing status, `.env.example`
  config.rs     the per-user settings file `settings.json` (0600, atomic, in `config_dir()`, `RELAY_CONFIG_DIR` overrides; tests have none unless they set it, so they never touch the developer's file):
                **version 2** = `Config { defs, profiles, active, interpreters, defaults, loop_stop, from_v1 }`. `defs` (`VarDef`: name, secret, required, description) is the shared list, kept in the file inside `profiles[0]` (*Default*) next to Default's own values. Every profile (Default too) gives a definition a `Cell`
                (`Value` / `SameAsDefault` / `FromShell`) **or none = *Not set*, which passes nothing and never falls back to Default** (an empty `Value("")` is a real value and is passed, overriding the shell); a profile may also have `own` variables. A variable added with `add_def` is Not set everywhere;
                `share_own`, `fill_from_default` (non-secret only, returns the secrets it skipped), `add_profile(name, Start::Blank | CopyOf(id))` (a snapshot), `rename_def` / `remove_def`, `gaps(id)` (required variables with no value) and `value_of` / `profile_vars` (what a profile provides, with the origin: profile, Default, shell) are the operations.
                Mock / Live (`mode_of`), the Responses API (`responses_api_of`) and the interpreter (`interpreter_of`) are per profile and fall back to Default's. `scrub_vars` lists every profile's values for the `Scrubber`. A file without `version` (v1: `env`, `run_mock`, `responses_api`, `loop_stop`) is read as Default's values and rewritten as v2 on the next
                save, with `migrated` kept in the file until the user dismisses the notice on the Profiles page; **keys it does not know are kept, a file that is not valid JSON or comes from a newer version is never overwritten**. `parse_dotenv` reads `.env` files. Plan: `docs/SETTINGS_WINDOW_DESIGN.md` (phases 0-2 are done)
  mcp.rs        MCP servers as a tool source (2.7): `McpServer { name, transport stdio|http, command, args, env (names), url, headers ($VAR), tools (filter) }` in `Graph::mcp_servers`
                (saved as `mcp_servers` only when there are any, so older files stay byte-identical), `problems` (same texts as the runtime), `vars` (for `ci::contract`, `Origin::Mcp`), `py` (the dict `_mcp_tools` gets).
                An agent's tool entry `mcp:<name>` enables the server. **A literal secret in a header or URL is refused**: `problems` reports it (`literal_secret` / `clean_url`; `_literal_secret` / `_url_secret` in `relay_run.py`, keep the two in step) and `McpServer::cleaned` removes it from everything written (`to_json`, `py`, share file, settings). Generated code: `tools=[..] + _mcp_tools("name", {..})` (`nodegen::MCP_HELPER`, same text in `relay_run.py`): lists the tools once per process
                with `langchain-mcp-adapters` and wraps each async tool in a synchronous `StructuredTool` that runs one session per call and returns its text. UI: State & tools "MCP servers", the inspector's tool list.
                Test: `runner::tests::an_agent_calls_the_tools_of_an_mcp_server` (server `fixtures/mcp/echo_server.py`, kept out of the `fixtures/*.py` glob: it is not a workflow)
  toollib.rs    the **tool library** (phase 4): `LibTool { id, revision, updated, requires, def }`, one `<name>.json` per tool (`format: relay-tool`) in `<settings folder>/tools` and the folders in `Config::tool_folders` (an earlier folder wins; saves go to the first;
                no folder = memory only, as in tests), `hash(def)` (FNV-1a of description, params, returns, body, trailing blanks ignored), `state(copy, lib)` = `UpToDate` / `NewerInLibrary(n)` / `EditedHere` / `BothChanged(n)` / `NotFound` from three things (the copy now, `ToolDef::origin.hash`, the library now),
                `diff` (line LCS). A workflow's tool is a **snapshot** with `origin { library, version, hash }` (saved in the project file, schema updated, ignored by the runtime), so a project runs without the library
  toolpage.rs   the library in the app: `Tool library` page of the Settings tab (My tools with Edit / Add to this workflow / Duplicate / Delete, Starter tools = the presets and built-ins with Duplicate to My tools, Library folders), `row_ui` (the library row of a tool card in State & tools),
                `App::tool_act` (`TakeLibrary` = Update / Revert / Use library's, `SaveToLibrary` = next revision or v1, `Detach`, `ToggleDiff`), `add_library_tool` (declares the variables a tool `requires` in the workflow's Environment, no value; `infer_requires` reads `os.environ` / `os.getenv` names, not `RELAY_*`)
  toolsync.rs   (step 3 of the starter-tool plan) saved workflows without a window: `scan(path, lib)` (`Scan { name, items: Vec<Item { tool, origin, state }> }`), `update(path, lib)` (replaces untouched copies: Relay's templates through `tooltpl::refresh`, library tools whose state is `NewerInLibrary`; edited / detached / not-found copies stay;
                writes **only the files that differ** between the regenerated folder before and after, or the single `.relay.json`; nothing is written when nothing changed), `find(path)` (a project folder, a file, or every project folder and `*.relay.json` below a folder, skipping `.git` `node_modules` `target` venvs `.relay`, links not followed).
                CLI: `relay --check-tools [--library DIR]... PATH...` and `relay --update-tools ...` print `status<TAB>path<TAB>tool<TAB>detail` for every linked tool that is not current and a `summary` line; exit 0 = all current, 1 = something out of date (after an update: left, such as an edited copy whose source also moved), 2 = a path could not be read or no usage. `--library` folders come before the settings folder's library.
                `Config::mcp_servers` (the MCP library) and `Config::share_file` (Team sharing page, `share.rs`) are saved like `projects`; `Config::projects` (max 50, most recent first, paths only; `App::remember_project` on open / create / save) feeds the **Workflows** section of the Tool library page (`toolpage::workflows_card`: per workflow name, linked / out-of-date chips, the out-of-date tools, Update, Update all, Refresh, + Add folder…, Remove from list; scanned when the page is shown and again when the library or the list changes; a workflow open in a tab is never written from there) and the "Saved in N workflows" line of a library tool
  share.rs      **team sharing** (Settings > Team sharing): the share file `relay-share.json` (`format: relay-share`, `version` 1): `tools` (a library file's fields plus `id`, no `updated`: files in git must not churn) and `mcp_servers`, sorted by name.
                `export(tools, servers)` -> `Export { text, notes }` (a header with a secret-looking name (`scrub::secret_name`) and a literal value is written as `Scheme ${HEADER_NAME}` and reported in `notes`: a pasted token never reaches the file),
                `parse` / `read` (refuses another format, a newer version, files over `MAX_BYTES`; an entry without id / name goes to `Bundle::skipped`), `plan(bundle, library, servers)` -> `Item { kind, name, status, about }` with `Status` = `New` / `Same` (tool: `toollib::hash` and `requires`; server: equal) / `Differs` / `Invalid(reason)` (bad tool name = a file name, so `../x` is refused, empty code, bad server per `McpServer::problems`, listed twice),
                `apply(bundle, choices, library, servers, now)` -> `Summary`: `Choice` = `Skip` / `Take` / `KeepBoth` (`Choice::default_for`: new comes in, **nothing that exists is touched unless chosen**). A new tool keeps the team's revision (`Library::put`), a replaced one gets `max(theirs, mine + 1)` so workflows holding the old copy see "newer in library", Keep both uses `Library::free_id` / `name_2`. **Export into an existing file** (`export_into(existing, tools, servers, resolutions)`, `conflicts`): entries already in the file stay; one of mine whose name the file has with other content (tool: hash / `requires`; server: equal after secret cleaning) needs a `Resolution` (`Replace`, or `Rename(new name)`, checked: valid, not taken in the file or the export) and without it the export is an `Err`, so nothing is written; the page (`ShareUi::existing`, `resolutions`) blocks the button until each clash is decided and never overwrites a file that is not a share file. Importing the same file twice changes nothing (that is the sync). Invalid entries are never written, a bad entry never stops the others. Never add timestamps or secret values to the file
  sharepage.rs  the **Team sharing** page (`Page::Share`; `ShareUi` is on `SettingsState::share`): the **MCP library** (`Config::mcp_servers`, saved in `settings.json`: names of variables only; `save_workflow_servers`, `add_library_server`, which declares the variables a server reads in the workflow's Environment without a value, as `add_library_tool` does), the share file path (`Config::share_file`, remembered), Export (tick tools / servers: `export_share`) and Import (`read_share` -> preview with a choice per entry -> `apply_share`). Logic lives in `share.rs`; test `settings_tab::tests::a_team_share_file_goes_out_and_comes_in_through_the_settings_page`
  toolpkg.rs    the library as the Python package `relay_tools` (phase 5): `files(tools)` (pyproject.toml, README, `relay_tools/__init__.py` with `__version__` = `0.<sum of revisions>.0` and `VERSIONS`, one module per tool; tools whose id is not a Python name are left out),
                `write` (replaces the `relay_tools` folder only), `run_dir()` (folder in `safefs::runtime_dir`, rebuilt for every local run and put in front of `PYTHONPATH` by `runview::run_env`). **Package mode** = `Settings::package_tools` (saved as `"tool_source": "package"`): `from_package(g, t)` is true for a tool with an `origin` whose name is still its
                library id; those are imported (`from relay_tools import x` in `export::langgraph_python`, `package_tool` in `tools/relay_run.py`) instead of written / built from the snapshot, everything else stays inline. **The Rust rule and the Python rule must stay equal.** `requirements(g)` adds `relay-tools>=0.N.0`
                (N = sum of the revisions the copies were taken at: the package is at least that). A missing package is a clean `DefinitionError` (exit 2); a package at another revision than the copy runs with a note on stderr. Imported (patched) graphs are not touched by Package mode. Runtime version 4
  profiles.rs   profiles in the app (phase 2): `App::profile` (the profile a tab runs with, an id; `Doc::profile`, new tabs start with the current one, `Config::active` is the one chosen last), `profile_id()` (falls back when the profile was deleted), `select_profile` (also sets the tab's Mock / Live and Responses API from the profile),
                the **Profiles page** of the Settings tab (`profiles_page`: profile chips with "n not set", Runs with, one card per variable with its state chips, own variables, add, Fill from Default, `.env` import = `import_dotenv`, delete with a second click, the *Effective environment* card that names the layer of each value and masks secrets,
                the migration notice and `move_to_workflow` for `PROJECT_SPECIFIC` variables such as `RELAY_PROJECT_DIR`). A profile chip next to Mock | Live in `chrome::run_controls`. `Meta.profile` (history) keeps the profile's **name** only; the run log has a "Profile" line and, for a Live run, a "Not set in this profile" note
  venv.rs       Relay's own environment `~/.relay/venv` (Settings > Python, *Create environment and use it*): `find_base` (versioned Pythons on `PATH` and Homebrew / MacPorts, as the Dock's `python3` is often too old),
                `merge_requirements` (the project's `runner/requirements.txt` plus what the open workflow needs; never `relay-tools`, which local runs get via `PYTHONPATH`), `start` -> `Job` (thread: `-m venv` then `pip install -r`, no shell,
                run in `~/.relay`, never a project folder; secret-named variables removed; output in `~/.relay/venv-install.log`). UI and `poll_venv` / `use_venv` (lists the interpreter and selects it in the profile) are in `settings_tab.rs`.
                This is the only place Relay installs packages, and only on a click with the list shown (a requirements file is untrusted input). `default_dir()` is `None` under `cfg!(test)`
  interp.rs     which Python a run uses and why: `resolve(tab, profile, project_dir, list)`: the Run option of the tab, else the selected profile's setting (Settings > Python; `Config::interpreter_of`), each an id of the interpreter list or a path as typed, else automatic; automatic looks for `.venv` / `venv` in the **project's** folder and up to 4 folders above it
                (never the folder Relay was launched from: `/` from the Dock), else `python3`. `detect` lists interpreters that exist as files (project venv, PATH, pyenv, conda, uv) and executes nothing; `verify` (explicit click, worker thread) runs `<python> -E -c <fixed script>` without a shell, in an empty temp folder, 20 s limit, and reads the version and the packages (`-E` rather than `-I`: `-I` would hide `pip install --user` packages that a real run finds). `App::run_python` -> `Choice { path, why }`, shown in Run options and as the run log's "Python" line
  docs.rs       document tabs: `Doc` (everything per workflow), `App::docs` / `active`, switch/open/close
  json.rs       dependency-free JSON; also parses the runner's event lines
                `to_string_readable`: lays results out for people (reports as indented text, not `\n` escapes); `RunState::node_out` / `final_state` and the log's result line use it, `final_json` (Copy) stays real JSON
  runtime.rs    the standalone runtime that ships in every project folder: embeds `tools/relay_run.py` (`RELAY_RUN_PY`), `runner_files(g)` (runner/relay_run.py +
                runner/requirements.txt from the providers of the models in use). The runtime is data-driven: it reads `relay.workflow.json` and builds the LangGraph at start-up
                (exit codes 0 ok / 1 failed / 2 bad definition / 3 human input needed / 4 timeout; `run`, `validate`, `graph`). Its node semantics are a Python port of `nodegen.rs` /
                `export.rs` / the state inference of `model.rs`: **change one, change the other**, `tools/check_authoring.py` (section 4, runtime parity) fails when they drift. Bump `RUNTIME_VERSION`
                in the file together with `projectdir::RUNTIME` for every change (a test compares them); definitions record the oldest runtime they need
  runner.rs     spawns tools/relay_runner.py (embedded with include_str!), JSON-lines events, stdin replies
  runlog.rs     the "Run" tab UI: status headline, input pane (the Mock | Live switch and Run / Stop live in `chrome::run_controls`), draggable split, grouped log
                (node headers, one-line turn rows, code blocks, filters, search), Result view. Painted headers/tags/times;
                egui layout only for text blocks. `status_line` / `totals_line` are also used by the status bar
                **Result tab:** `RunState::results` (one `NodeResult` per return of a node) is shown node by node (latest open, earlier runs folded) with the whole final state folded at the end
                **Folding:** prompt and result lines (`LineKind::Prompt` / `Update`) fold under their title (`fold_title`, `RunState::line_open`, folded by default; Collapse all folds them, Expand all opens them; a search keeps them open)
  undo.rs       undo / redo, pure logic: `History` (one per tab, `Doc::history` / `App::history`) keeps `model::Snapshot`s (everything an edit can change; **not** `provenance`). `App::app_ui` calls
                `observe` once per frame **after** the panels ran: a graph that differs from the last recorded state opens an edit group, which becomes one step once edits pause `SETTLE` (0.6 s, from
                `App::last_edit` or the group's start) with no mouse button held, so a drag or a burst of typing is one step and **no edit path needs to report itself**. `undo` / `redo` close an open group
                first; a new edit drops redo; `LIMIT` 100 steps; `Graph::restore` never lowers `next_id` (ids are not reused). Keys: Cmd/Ctrl+Z, Cmd/Ctrl+Shift+Z, Ctrl+Y (not while a text field has focus: it
                keeps its own undo), buttons next to the zoom card (`canvas.rs`). `App::after_history` drops a selection that points at what is gone and marks the tab unsaved
  scrub.rs      `Scrubber`: removes secrets (exact values of secret variables, key shapes, `password=` assignments, JSON fields with secret-like
                names, PEM private keys) from every runner event and stderr line before the UI stores it
  history.rs    run history on disk: `Recorder` (one `run.jsonl` per run in `<project>/.relay/runs/run-<unix>/`, a `meta.json` once it ended, a `.gitignore`
                with `*` in `.relay/`), `list`, `delete` (by id, only `run-…` folders that `list` shows), `Meta`, `Outcome`, the record builders, UTC date / age text. Keeps `KEEP_RUNS` (30) runs; past 64 MB a file keeps every record with its texts cut to 600 characters (hard stop at 78 MB)
  runreport.rs  pure functions of `RunState`: `timeline` (lanes, bars, call marks), `summary` / `compare_totals` / `compare_nodes` / `compare_state`, `trace_json`
  runpanes.rs   Run tab panes of phase 3: `timeline_view`, `compare_view`, `App::history_list` (tick boxes, Select all, two-step Delete: `App::hist_sel` / `hist_confirm`, UI only; `delete_past` never touches `RunState::recording_id`), `outcome_band` / `outcome_row`, `open_past`, `compare_past`, `export_trace`
  runturn.rs    pure log logic, no egui: turns (a model call plus the tool calls after it), folding of earlier turns
                (`plan`), one-line tool input, `[exit code N]` outcome
  runview.rs    RunState, start/stop/answer/poll, event handling (`apply_event`), log groups, per-node run status for canvas badges (`node_run`, plus `node_count` / `node_preview` for the badge tooltip)
  settings_tab.rs  the **Settings tab** (phase 1 of `docs/SETTINGS_WINDOW_DESIGN.md`): a tab of its own at the right end of the workflow tab row, **not a `Doc`** (`App::settings_tab: SettingsState { open, active, page, .. }`,
                `open_settings(page)` / `close_settings`; `switch_to` clears `active`, the tab stays open). Opened by the gear in `doctabs_ui` or `Ctrl/Cmd+,`; `Ctrl/Cmd+W` closes it first. While `active`: `app_ui` draws
                `settings_tab_ui` instead of `canvas_ui` (library / inspector hidden), `tabs_ui` shows only a "Settings" header (no Graph / State / Run tabs, no run controls), `status_ui` names the settings file, and the canvas
                shortcuts (Delete, V H C A, Cmd+Enter) are off, so a key never reaches a workflow you cannot see. Pages: Team sharing (`sharepage.rs`, below), General (path, Reveal, Export without secrets = `Config::without_secrets`, two-step Reset), Python (the chosen
                interpreter = the active profile's `interpreter` or Auto; list with Verify / Remove; Add by path; Detect), Run (auto-stop, moved from the Run options), New workflows (`Config::defaults` -> `App::new_graph`, used by New, the + tab,
                the last-tab-closed blank and New project), Files (`collect_files`: settings file, run history of every open project's `.relay/`, runner scripts, temp project folders; sizes are counted when the page opens or on Refresh).
                Edits are written at once through `config::save`. Verify runs `interp::verify` on a worker thread (result by channel, polled each frame). Profiles is phase 2 (`profiles.rs`); later phases add the Tool library, Models and History pages
  rundash/      the **Run viewer** tab (phase A of the observability plan): a singleton tab left of Settings (`App::rundash: RunDashState { open, active, pick, .. }`, `open_rundash` / `close_rundash`, `overlay_active()` = Settings or Run viewer in front, which switches the canvas shortcuts and panels off; `Ctrl/Cmd+Shift+R`, `Ctrl/Cmd+W` closes it first; `switch_to` and `open_settings` clear `active`).
                `report.rs` **`RunReport`** is the one neutral model the page draws (everything but id / title / status optional: a source with less data still renders, panels say "not provided"); `from_run(&RunState, ..)` builds it from a live or replayed run (passes = log groups, cache per pass from the model lines, per-call samples from `RunState::history` (`CallPoint::cached`)),
                `title_of_input` finds the run's task in its input. `source.rs` **`RunSource`** (`id`, `name`, `status` Ready / Needs(why), `caps` {range, workflow_filter}, `list(&Query)`, `load(id)`, `link`) is the interface every source implements; `Worker` runs calls on a thread and answers over a channel (`Reply` carries a request number, stale answers are dropped).
                `local.rs` `LocalSource` = the saved runs of `<project>/.relay/runs` (replayed through `RunState::replay`); the run going on now is not a source: the page builds it straight from the tab (`Pick::Live`, rebuilt when lines / groups / status change or twice a second while it runs).
                `palette.rs` **`Palette`** (dark = the Figma design, light = Relay's colours): the page never uses `theme` constants; it follows the system appearance until the app gets its own Light / Dark / Auto setting (`RunDashState::dark_pref` forces one). `view.rs` draws the page with the painter from fixed section heights (`page_height`). Tests: `app::smoke_tests::the_run_viewer_*`.
                **Activity view** (`activity.rs` draws it, `steps.rs` builds `RunReport::steps` from the log lines, turns nested with `runturn::nest`, plus `RunState::in_flight` for calls that have not ended): replaces the page body (`ActivityState::open`; chip / row of *Recent activity*, `view::Action`), a virtualized list (fixed `ROW_H`; a step is keyed by pass + place in it) and a detail pane (beside the list from 900 px, else below; long texts cut until *Show all*). It draws from `RunReport` only, plus `activity::Live` for the live run (ticking times, streamed reply, Retry, Answer in Run tab). A source without steps says so. **Follow** (live only, on until the user clicks, moves by key, searches or scrolls up: `ActivityState::paused`), keys (`activity::keys`; `Esc` is handled in `mod.rs`), search (matches cached per report in `ActivityState::found`, as texts are large) and **Export** (`activity::markdown`: every step through the same `detail_of` as the screen; `App::export_activity` writes it with `safefs::write_atomic`). A provider sends them as `run.steps` (`contract.rs` documents the shape; newest `MAX_STEPS` 5000 kept, `dropped` shown). Not built: the design's agent filter (`docs/ACTIVITY_VIEWER_DESIGN.md`). Tests `app::smoke_tests::the_activity_view_*`.
                **Langfuse (phase B, done)**: `langfuse.rs` `LangfuseSource` runs `tools/relay_obs_langfuse.py` (embedded with `include_str!`, standard library only) as `python -I -c <script>` on the tab's interpreter (`App::run_python`); `exec.rs` `call` speaks the **provider contract** (one JSON request on stdin, one JSON answer on stdout, a 45 s limit, 8 MB cap, no shell, answer parsed then scrubbed with `Scrubber::value`; keys and `LANGFUSE_HOST` only through the environment, which is just the `LANGFUSE_*` and proxy variables of the workflow / profile / shell); `contract.rs` documents the contract and reads it into `RunEntry` / `RunReport` (every field optional, wrong types skipped, counts capped). The viewer header has Source, a range (Last 24 hours default / week / month: `Range`, `Query::from_unix`) and **All traces** (`Query::workflow`, default off). Traces of a workflow carry the tag `relay-workflow:<name>`: `relay_run.langfuse_metadata` (runtime 29) sets `config["metadata"]["langfuse_tags"]`; Relay passes `RELAY_WORKFLOW` (`runview::run_env`) so imported graphs get it too. The script maps LangGraph spans to passes (children of the root span), model calls to `calls` (cached tokens from `usageDetails`), `TOOL` observations to tool counts, and `steps_of` makes the Activity steps (model and tool calls, events, innermost errors; inside a `TOOL` = a sub-agent, one level deeper). It keeps at most 2000 steps and cuts the longest texts to fit a shared budget, as Relay reads at most 8 MB. Tests: fake HTTP server in `langfuse::tests`, `app::smoke_tests::the_run_viewer_asks_langfuse_*`.
                **Planned (phase C):** custom providers configured only in the per-user settings file (never from a workflow, which must not make Relay run a program) speaking the same contract, a Settings "Observability" page, the contract documented in `docs/`, a sample provider in `fixtures/`, a conformance test; the trace id in a saved run's `meta.json`
  toolparams.rs  the parameter rows of a tool card (State & tools, and the library editor in `toolpage.rs`): `parse` / `join` / `problems` are pure, `ui` draws one row per parameter (name, type + type menu, default, up / down / remove, + Add parameter). `ToolDef::params` stays **one Python parameter list**, the only thing exporter, runtime, library and project files read; the rows are an editing view. The rows are remembered in egui memory (`Memory`, so a row with no name yet survives) and the text is rewritten **only on an edit**, so showing a list never changes it; a text that differs from what the rows last wrote (library update, revert) is read again. A list `parse` cannot show (`*args`, `**kwargs`, `/`, `*`, unbalanced brackets) falls back to the single text field
  settings_view.rs  "State & tools" tab (state fields, tools, settings, generated-code preview); a tool card folds to one line (`App::tools_folded`, by name, `built-in:<name>` for built-ins; UI only, not saved)
  ui_kit.rs     plain-egui form widgets used by inspector / settings / run (the canvas stays painter-drawn)
fixtures/       sample LangGraph files and `*.relay.json` projects; used by importer tests (include_str!) and tools/
workflows/      tracked example workflows: `dev_pipeline.relay.json` (also a test input and scanned by check_authoring.py: do not rename) and two trace JSONs; `WeatherHelper/` is an example project folder
schemas/        `relay.workflow.schema.json` (embedded by `projectdir.rs`)
tools/
  check_langgraph.py   compares importer/exporter against real LangGraph
  check_authoring.py   exports fixtures/*.relay.json and workflows/*.relay.json, compiles with real LangGraph, runs with the mock model
  relay_run.py         the standalone runtime that ships in every project (embedded by `runtime.rs`); ignores pause / step / breakpoints by design
  relay_runner.py      the run harness (JSON events on stdout; user prints go to stderr)
  relay_obs_langfuse.py  Langfuse source of the Run viewer (embedded by `rundash/langfuse.rs`)
docs/
  LANGGRAPH_CAPABILITIES.md   what LangGraph offers vs. what Relay builds
  EXPORT_RUNNER_PLAN.md       project folder / runner export plan and decisions
  SETTINGS_WINDOW_DESIGN.md   Settings tab, profiles and tool library plan
  ACTIVITY_VIEWER_DESIGN.md   Activity view of the Run viewer
  AGENT_AS_TOOL_DESIGN.md     sub-agents (agent as a tool)
IMPROVEMENTS_21DEC.md  checklist of LangGraph gaps and follow-ups
```

Module dependencies (there are cycles, for example `model` <-> `nodegen`, `model` <-> `tooltpl` and `export` <-> `nodegen`;
do not assume a module can be taken out on its own).
Layers (an arrow means "uses"):
* Core: `pysrc` and `json` use no other module; `importer` -> `pysrc`, `model`, `layout`; `model` -> `env`, `mcp`, `nodegen`, `tooltpl`, `toolparams`,
  `importer` (the `Provenance` type) and, for the look of each node kind, the UI modules `icons` and `theme`; `export` -> `model`, `importer`, `nodegen`, `toolpkg`, `env`, `json`.
* Project and persistence: `projectdir` (folder v2), `project` (single file v1), `folder` -> `projectdir`, `merge`, `ci`, `runtime`; `docs`; `config` -> `env`.
* Run pipeline: `runview` -> `runner`, `runtime`, `scrub`, `history`, `interp`; `runlog`, `runpanes` -> `runview`, `runreport`, `runturn`.
* Settings and tools: `settings_tab`, `profiles`, `toolpage`, `toolparams` -> `config`, `toollib`, `tooltpl`, `toolpkg`, `toolsync`.
* UI: `main` -> `app` -> {`canvas`, `library`, `inspector`, `chrome`, `settings_view`, `settings_tab`, `runlog`, ...} -> `model`, `theme`, `icons`, `ui_kit`.

## 3. Core data model (`src/model.rs`)

* `Graph { nodes, edges, state_fields, tools, settings, env, mcp_servers, base_dir, provenance }`. Node ids are `u32`
  allocated by the graph (`add_node`, `push_node`); never reuse or renumber them: `Provenance` maps
  ids to source text.
* `Kind`: `Start, Conditional, Merge, End, Agent, Tool, UpdateState, Human, Subgraph`. `Kind::label()` is the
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
  outputs, ...). For nodes built in Relay, `node_key_and_rule_issues` also requires that declared state fields and the
  keys nodes write (output / context / answer / update keys) are Python names, that a rule-based router's branch without
  a condition is the last one and the last one has none (the generator returns the last branch unconditionally, so a
  condition there was silently ignored), and that conditions and update values pass `model::expr_problem` (empty,
  brackets, unterminated string, `=` instead of `==`, several statements; not a full parser). `relay_run.py`
  `problems_of` reports the same keys and branch order. A declared state type runs as Python when the graph is built, so both accept only plain types (`model::type_allowed` = `relay_run.type_allowed`: names, `[..]`, `|`, constants, no calls), report the same text, and export writes `object` for the rest. `problems_of` reports the same keys and branch order (`node_key_and_rule_problems`) and compiles every expression;
  **keep the two in step**. LLM routers are exempt from the branch rules (their branches are descriptions).
  `parallel_write_issues` (runtime: `parallel_write_problems`, identical text) walks every fan-out (one output port with
  several targets) step by step, as LangGraph's supersteps run: two nodes on different branches that write one key
  (`Graph::node_writes`; tool nodes count as writing nothing) in the same step without a reducer (`model::has_reducer`:
  `Annotated[type, reducer]`) are reported. Router destinations are alternatives, a join target merges branches.
  A reducer field's initial value comes from `model::base_type` (same in `relay_run.default_input`).
  `Graph::connect` replaces an existing edge on the same output port only for
  Conditional sources (other nodes may fan out); **`Graph::connect_also`** (Shift-drop on the canvas) adds a destination to a
  branch instead, and `Graph::targets(from, port)` lists them in edge order. A branch with several destinations is exported as
  `add_conditional_edges(src, lambda state: {"b": ["b:x", "b:y"], ...}[router(state)], {"b:x": "x", ...})`
  (`export::branch_keys` / `fan_out_lambda`; `relay_run.branch_keys` is the same rule): the router function stays unchanged,
  a single-destination branch keeps its name as key (so routers without a fan-out export byte-identically as before), and
  the importer reads the lambda back (`fan_out_path`, fixture `branch_fan_out.py`). Their writes are checked by `parallel_write_issues`.
* **Map routers** (`Node::maps`: a rule router with `cfg.map_over` set; `cfg.map_as` is the item key): branch 0's nodes run once per
  item of the list, in parallel, each with `{**state, map_as: item}` (LangGraph `Send`); branch 1 (the default) is taken for an
  empty list. Generated as `return _send_each(state, "list", "item", ["worker", ...]) or "<default>"` (`nodegen::map_router_def`,
  `router_def_in`; helper `SEND_EACH_HELPER`, the same text in `relay_run.py`, a `runtime` test compares them); the path_map only
  draws the edges (never the fan-out lambda). `map_issues` (runtime `map_problems`, same texts): keys are Python names and differ,
  exactly two branches, the empty-list branch has one destination, no End among the workers, and **every key a worker writes has
  a reducer** (one write per item). Rule conditions are kept but ignored in this mode. `Graph::make_map_router` (the inspector's
  third mode) keeps the first and the default branch. The importer reads the generated body back (`Cx::map_router`, fixture
  `map_reduce.py`). Test: `runner::tests::a_map_router_runs_its_worker_once_per_item_in_parallel`.
* **Command routing** (`Node::commands`: an Update-state node with `rules`): one output port per rule (`output_count`), the
  last rule the default; it returns `Command(update=update, goto=..)` per branch (conditions see the state before its
  update) with `-> Command[Literal[..]]` (`nodegen::node_def_in`; the runtime's `update_unit(n, gotos)` + `destinations=`).
  Its edges are never written as `add_edge` and cannot be join sources. `Graph::set_commands` switches it (inspector:
  *Pick the next node here*); `branch_rule_issues` checks its rules like a rule router's.
* **Subgraphs** (`Kind::Subgraph`, `NodeCfg::subgraph` = a project folder relative to `Graph::base_dir`, `subgraph_inputs` (its key, ours) /
  `subgraph_outputs` (ours, its key); none = the keys both workflows have, `nodegen::subgraph_keys` = `relay_run.subgraph_keys`):
  * `base_dir` is not saved. `projectdir::read_dir`, `App::open_project` (single file: its folder), `write_folder` and merge Apply set it.
    The in-app run writes absolute subgraph paths into its temp copy (`Graph::clone_for_run` in `runview::write_definition`).
  * Generated: `_<IDENT>_MODULE = "<the child's generated module>"`, `_<ident>_graph()` =
    `_subgraph_module(..).graph.compile()` (no checkpointer: it uses the run's), and the node returns
    `_subgraph_call(graph, state, ins, outs, json.loads(<child initial input>))`. `SUBGRAPH_HELPER` has the same text in
    `relay_run.py`. `nodegen::subgraph_of` reads the child (cached by a fingerprint of its files, as the code preview asks
    every frame) and detects cycles with a thread-local stack.
  * A missing folder or a cycle becomes a `raise` in the generated function, with the same text as the runtime's
    `DefinitionError` (`build_app(.., nested=..)`, which compiles a nested definition without a checkpointer or
    breakpoints). `issues()` does no IO: it reports only an empty path and bad keys.
  * The importer marks `add_node("x", name)` as a subgraph when `name = something.compile()`, and also
    `add_node("x", b.compile())` (fixture `subgraph_compiled.py`); its code stays in the source.
  * Test: `runner::tests::a_subgraph_node_runs_another_project_and_a_cycle_is_refused`.
* **Reliability** (`NodeCfg::retry*`, `cache` / `cache_ttl`, `defer`, `on_error` / `error_key`; any node that does work):
  * Generated by `export::reliability_args` (`add_node(.., retry_policy=RetryPolicy(..), cache_policy=CachePolicy(..), defer=True,
    error_handler=_on_error(key, target))`). The runtime's `reliability_options` passes the same options.
  * Retry details are written only with `retry > 0`; `retry_on` names go through `_exceptions([..])`.
  * `_exceptions` / `_on_error` are `nodegen::RELIABILITY_HELPER`, with the same text in `relay_run.py`.
  * Any caching node makes the graph compile with `cache=InMemoryCache()` (`export::uses_cache`). A patched imported
    module keeps its own `compile()`, so a cache there needs the user's `cache=`.
  * The error handler replaces the node's edges on failure: only the target runs, and End is allowed. It counts as a way
    into its target (`issues()` "no incoming edge"), and its key (`model::error_key_of`, default `error`) is a state field.
  * Checks: `reliability_issues` / `reliability_problems`, with the same texts.
  * Unset = LangGraph's defaults: these are graph structure, not environment knobs.
  * Test: `runner::tests::a_failing_node_is_retried_then_handled_and_a_cached_node_runs_once`.
  * **Async code and timeouts (4.3c)**: `NodeCfg::code_async` (Tool nodes) and `timeout` (seconds; not Human).
    * **Decision: graphs stay synchronous.** LangGraph runs async nodes and enforces `timeout=` / `TimeoutPolicy` only
      under `ainvoke` / `astream`; a plain `invoke` fails on an async node, and a sync node with a timeout is refused.
    * Such a node is added as `_bounded(fn[, seconds])` (`export::add_node_args`, runtime `build_app`).
      `nodegen::BOUNDED_HELPER` has the same text in `relay_run.py`.
    * An `async def` runs through `asyncio.run(asyncio.wait_for(..))`, so it is really cancelled.
    * Sync code runs in a **daemon** thread with a copied context: `join(seconds)`, then `TimeoutError`, and the call is
      abandoned. A thread-pool worker would be joined at interpreter exit and hold a CI run until the slow call ended.
    * Checks: "a timeout does not apply to a human input node", "only a Python step can have async code".
    * Test: `runner::tests::async_python_steps_run_and_slow_nodes_time_out`, which also checks the process exits
      promptly.
* **Sub-agents** (`NodeCfg::subagents` on the caller, `ask_description` on the asked agent; `docs/AGENT_AS_TOOL_DESIGN.md`):
  one `ask_<ident>(task)` tool each, running that agent with its own settings and an empty conversation; it returns the
  text (answer fields as JSON) and writes nothing to state. An asked agent with no edges, handoff or "on failure" into it
  is a **helper** (`Graph::is_helper` = `relay_run.is_helper`): no `add_node`, no output key needed, no state writes.
  Generated code reuses the `_<ident>_agent()` factory; the caller runs inside `_tools_see(state)`. Checks
  (`subagent_issues` / `subagent_problems`, same texts): no cycles; an asked agent has a description and no handoffs or
  "ask first" tools. `Graph::set_ident` keeps callers pointing at a renamed node. **Run log:** the `ask_*` tool carries
  `metadata = {"relay_agent": ident}` (generated code and runtime), so the tracer adds `agent` and `via` (the ask call's
  id) to the `llm_*` / `tool_*` events below it; `CallInfo` keeps them, `runturn::nest` groups those lines and `runlog`
  draws them under the call (in an opened turn; flat below the group while the call still runs). Turns, their tokens and
  `llm_token` are the node's own: sub-agents do not stream, their cold prompt cache is not counted against the node, and
  repeated-call detection is per ask call. Node and run totals include them. Test: `runner::tests::agents_ask_other_agents_as_tools_in_the_module_and_the_runtime`.
* **Agent handoffs** (`NodeCfg::handoffs`, idents): one `_handoff(node, output_key)` tool each (`nodegen::HANDOFF_HELPER`, the
  same text in `relay_run.py`), returning `Command(goto=node, graph=Command.PARENT, update={output_key: task})`; this works
  although the agent's graph is invoked inside the node function (LangGraph re-targets the parent command to the outer
  graph). The agent's `add_node` gets `destinations=(..)` (LangGraph's drawing then omits the node's static edges, which
  still run; `check_langgraph.py` adds the builder's static edges for that reason). A handoff counts as a way into its
  target (`issues()` "no incoming edge"). `handoff_issues` / `handoff_problems`: existing working nodes, not itself, once.
  The tracer reports the `ParentCommand` that ends the agent as `node_end`, not `node_error`. The mock model calls the first
  `transfer_to_*` tool the prompt names. Tests: `runner::tests::command_routing_and_an_agent_handoff_run_in_the_module_and_the_runtime`,
  fixture `command_authoring.py`.
* `port_offsets(n, width)`: horizontal port positions; spacing is 72 px, tightened for many ports.

### Project formats (`project.rs` vs `projectdir.rs`)

| | `project.rs` | `projectdir.rs` |
| --- | --- | --- |
| Format | single `*.relay.json` (v1) | folder `relay-project` v2: `relay.workflow.json`, `relay.layout.json`, `prompts/`, `notes/`, `nodes/`, `tools/`, schema |
| Used by | tabs opened from a single file, `--dump` / CLI, fixture tests | New, Open folder, Save, the external-change watcher, merge (`folder.rs`) |
| Imported graphs | still saved as the single file | refused |

### Document tabs (`src/docs.rs`)

* The **active** document lives in `App`'s own fields (`graph`, `sel`, `pan`, `zoom`, `run`, `project_path`,
  `unsaved`, ...) so every panel works on "the current workflow". Other documents are parked in `App::docs`
  as `Doc`; `switch_to` swaps them (`capture` / `install`). The slot `docs[active]` is a placeholder: never
  read it. When adding a per-workflow field, add it to `Doc`, `Doc::new`, `capture` and `install`; global UI
  state (tool, snap, search, inspector_open, toast, modals) stays on `App`.
* Always open graphs through `App::open_graph(graph, name, reuse_pristine)`, never by assigning
  `self.graph`. `is_pristine()` (the startup sample or an untouched blank) is replaced instead of keeping a
  useless tab. There is always at least one tab (`close_doc` on the last one leaves a blank workflow).
* Undo / redo is per tab (`Doc::history`, captured / installed like the graph). A reload from disk (`folder::adopt`, Apply of a merge) is a step too: undo goes back to what was on screen before it.
* Background runs: `RunState::poll` is called for every document each frame (`App::poll_run`), so a run
  continues and finishes while another tab is in front. Closing a tab drops its `Handle`, which kills the
  Python process.
* Layout: `DOCTABS_H` bar between the top bar and the Graph / State & tools / Run tabs.

### Authoring model (graphs built in Relay)

* **Environment (`src/env.rs`, `src/config.rs`)**: `Graph.env` (per workflow, in the project file) and `App.config` (`settings.json` in
  `config::config_dir()`, override with `RELAY_CONFIG_DIR`; its Default profile holds the shared list of variables). The layers of a local run, lowest to highest: the shell Relay was started from, the **profile the tab runs with**
  (`App::profile_vars`; a profile gives exactly what its cells say: another profile is *not* layered over Default), the workflow's own values (they win; an empty one means "not set here"). A profile's empty value is passed (it beats the shell on purpose).
  `App::effective_env` (profile values, then the workflow's non-empty ones) is what `Handle::spawn` puts into the Python process environment; `missing_env`, `tracing_for` and the Options count take `profile_vars()` too. **Secret values must never reach project files,
  exported Python, logs or toasts**: `env::to_json(.., false)` drops them, the run log prints names only.
* **Design rule: configuration comes from the environment, never from hardcoded defaults.** A variable that needs
  a value (provider keys and base URLs, `LLM_MODEL`, tracing and tuning knobs such as `LANGFUSE_FLUSH_INTERVAL`
  / `LANGFUSE_FLUSH_AT`, `LANGFUSE_HOST`, ...) is set by the user in the workflow's Environment table (State &
  tools), or in the global one, and is the only place it is "hardcoded". `tools/relay_runner.py`, `runview.rs`
  and generated code only read it (`os.environ`) and must not `setdefault` / inject a value for it. If a
  tunable needs a value to work well, document the variable and the recommended value (README, UI hint,
  or the run log's status line) instead of baking it in. The only variables Relay itself sets are its own
  `RELAY_*` plumbing (`RELAY_PROJECT_DIR`, `RELAY_OPENAI_RESPONSES`, ...), which are not user configuration.
  **Every new knob follows this pattern (framework design language; check it in review):**
  1. *Each tunable of the framework has an environment variable.* Model-call and agent behaviour use `LLM_*` (`LLM_TIMEOUT`, `LLM_MAX_RETRIES`, `LLM_REASONING_EFFORT`,
     `LLM_KEEP_TOOL_RESULTS`, `LLM_CLEAR_AFTER`); tool templates use `RELAY_<TOOL>_*` (`RELAY_SHELL_*`, `RELAY_READ_FILE_*`, `RELAY_GREP_CHARS`, `RELAY_GIT_DIFF_CHARS`,
     `RELAY_LIST_DIR_ENTRIES`, `RELAY_CODEGRAPH_CHARS`). A number written into the runtime, the generator or a template that changes what a run does is a bug.
  2. *Precedence: the node's own setting, then the variable, then nothing.* A per-node field (`NodeCfg`) uses an "unset" value (0 / empty) that means "from the
     environment"; a value set on the node wins. Unset everywhere = the feature is off or the provider / library keeps its own default: never a Relay default.
  3. *Exception, output budgets of tool templates only:* a tool cannot return unbounded text, so its limits have a fallback in the template, read through
     `env_limit("RELAY_…", fallback)` (`tooltpl/prelude.py`; a bad value falls back) and listed in the template's header comment / README. Nothing else gets a fallback,
     except the built-in `bash` tool, whose output cap (10 000 characters) and longest timeout (600 s) are fixed in its code with no variable.
  4. *Same rule in both places:* the generated helper (`nodegen.rs`) and `tools/relay_run.py` read the same variables with the same precedence and the same
     `ValueError` text for a bad value; add a `runner::tests` test that checks both (pattern: `clearing_settings_come_from_the_environment_unless_the_node_sets_them`).
  5. *Make it discoverable:* an `env::PRESETS` entry (Add variable), a hint in the inspector naming the variable ("0 = LLM_…"), the schema `description`, a README line.
* Model fields (`cfg.model`, `cfg.router_model`) are `provider:model`, `$VAR`, `$VAR|fallback`, or empty = use
  `Settings.default_model` (default `$LLM_MODEL|anthropic:claude-sonnet-5-5`). Always go through
  `Graph::model_of` / `Graph::resolved(node)` before generating code; nodegen turns `$VAR` into
  `os.environ[..]` / `os.environ.get(..)`. Mock runs fill unset model variables with a placeholder.

* **Built-in tools** (`BUILTIN_TOOLS` = `bash`, `codegraph`; `ToolDef::builtin(name)`): not stored in `Graph.tools`.
  `Graph::available_tools()` / `find_tool()` add them to every workflow, `nodegen::tools_for` writes a built-in's `@tool` only when an agent enables it, and a
  tool of the workflow with the same name (State & tools -> "Customize…") shadows it. Commands run through
  `subprocess.run(shell=True, cwd=root, stdin=DEVNULL, timeout)` with `root = $RELAY_PROJECT_DIR or os.getcwd()`, output
  capped at 10 000 characters, ends with `[exit code N]`. `bash` passes an allowlist of variables only (like `run_shell`'s `child_env`, plus `RELAY_BASH_KEEP_ENV`). `runview::project_dir` (saved `.relay.json` folder, else the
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
  `sh -c` / `eval` / `find -exec` payloads checked recursively, `rm` / `mv` / `cd` / `find -delete` limited to the project, credential paths (Relay's own settings folder included) and secrets files (`is_secret`) refused;
  `write_reason` refuses commands that change files (heuristic; only a `.log` redirect is exempt, narrower than the framework's `.txt` / `.out`). The command gets an allowlisted
  environment (`child_env`), never keys. Configured by `RELAY_SHELL_TIMEOUT` / `_MAX_TIMEOUT` / `_KEEP_ENV` / `_DENY_EXTRA` / `_POLICY`, read from the environment (design rule). Added since: a command with `\"` outside quotes (escaped twice) is not run and the answer shows the fix; a pipeline whose output holds `command not found` but exits 0 gets a note; the same command with the same output `RELAY_SHELL_REPEAT` (3) times in a row gets a "stop repeating" note (state in `sys.__dict__`, per process); in a git repository the same command (and timeout) that already ran `RELAY_SHELL_REPEAT` times in a row with no file changed (`workspace()`: HEAD plus size and time of every `git status` entry, ignored files left out) is **not run** and the answer repeats the end of the last result (revision 5); a command that only reads (`better_tool`: `git diff`, `git show` without `rev:path`, `cat` / `head` / `tail` / `sed -n` of a file, a shell `grep` / `rg`, `ls` / `find`; only the first command of each pipeline counts) still runs and gets a note naming the dedicated tool (revision 3). Left out: the framework's `repeat`, other rerun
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
* `NodeCfg.resume` (agents, "Continue its own conversation when a loop comes back"): the agent keeps its own conversation (prompts, tool calls, results, answers; system messages left out) in the state key `model::conversation_key(ident)` = `<ident>_conversation` (type `list`, added by `all_state_fields`) and a later visit sends it before the new prompt, so a looped agent does not re-read what it already read and the provider's cache matches the earlier part. Generated code and `relay_run.agent_node` do the same; test `runner::tests::an_agent_that_resumes_gets_its_own_earlier_conversation_on_the_next_visit`. Pair it with `keep_tool_results` (the conversation grows each round) and drop the agent's own output key from its `context_keys` (it is already in the conversation).
* **Deterministic status routing**: a rule or update expression may call `status(text)`; `nodegen::py_expr` / `relay_run.py_expr` rewrite it to `_status(..)` (`nodegen::STATUS_HELPER`, the same text in `relay_run.py`, a `runtime` test compares them), which returns the value of the first `STATUS: x` / `VERDICT: x` line in lower case ("" when none; markdown around the label ignored). `status(state.test_report) == "pass"` is an exact match (`pass_needs_seam` is not `pass`) and costs no model call: prefer it over an LLM router when the agent writes a status line. Test: `runner::tests::status_rules_route_on_the_reports_status_line`.
* **LLM routers** ask through `_ask_route(llm, prompt, routes, router, instruction="", structured=False)` (`nodegen::ASK_ROUTE_HELPER`, same text in `relay_run.py`, a `runtime` test compares them): the prompt, the routes with descriptions, then `NodeCfg::router_instruction` (`{routes}` = the names; empty = "Answer with exactly one of: {routes}", the old prompt). `router_structured` uses `with_structured_output` with a `choose_route` schema (`route` enum + `reason`); the mock model answers that tool with the first route. Test: `runner::tests::an_llm_router_answers_through_a_tool_after_its_own_instruction`. Text replies are read with `_route(reply, routes, router)` (`nodegen::ROUTE_HELPER`, the same text in `relay_run.py`, a `runtime` test compares them): the whole reply or its first line equal to a route name (markdown / quotes stripped), else exactly one name as a whole word (`pass` is not in `pass_needs_seam`); no match or several -> the last route **plus a line on stderr naming the reply** (never silent). Temperature: the node's `temperature`, else `LLM_ROUTER_TEMPERATURE` (`_env_temperature`, `nodegen::ENV_TEMPERATURE_HELPER`, `nodegen::router_model_call`), else none; no fixed 0. Test: `runner::tests::an_llm_router_reads_the_reply_strictly_and_takes_its_temperature_from_the_node_or_environment` (generated module and runtime, end to end).
* `NodeCfg.context_keys` (agents): state keys whose values are appended to the user message as `## <Key in words>` sections by the generated `_sections` helper (empty values left out; a key the
  prompt already inserts as `{state.key}` is skipped; the agent's own answer key is labelled "Your previous ..."). This is how a later agent gets an earlier one's output (preflight -> developer / tester / reviewer).
  The inspector lists `Graph::context_candidates` (keys written by other nodes first, then run inputs) as checkboxes. Tests: `nodegen::tests::agents_take_earlier_outputs_as_labelled_sections`, `runner::tests::context_keys_reach_the_model_and_empty_ones_do_not`.
* **Reasoning effort**: `NodeCfg.reasoning` (one of `model::REASONING_LEVELS`, empty = environment) and `LLM_REASONING_EFFORT`. `_llm_options(reasoning="")` adds `reasoning_effort=`: the node's value
  (passed as `**_llm_options("low")` by `nodegen::model_call`, `new_chat_model(.., reasoning)` in the runtime) wins over the variable; unset adds nothing. Same rule in `LLM_OPTIONS_HELPER` and
  `relay_run._llm_options`; an unknown level is an `issues()` entry and a `ValueError` at run time. Test: `runner::tests::reasoning_effort_comes_from_the_environment_unless_the_node_sets_it`.
* **Sampling options** (2.5): `LLM_MAX_TOKENS`, `LLM_TOP_P`, `LLM_SEED` join `LLM_TIMEOUT` / `LLM_MAX_RETRIES` / `LLM_REASONING_EFFORT` in `_llm_options` (`nodegen::LLM_OPTIONS_HELPER`, the same text in `relay_run.py`, runtime 18; parity test `runtime::the_runtime_reads_report_status_lines_like_generated_code`). Per node (runtime 19): `NodeCfg::llm_timeout` (0 = env), `llm_max_retries` / `top_p` / `seed` (`None` = env), `max_tokens` (0 = env), passed as keyword arguments that win (`**_llm_options("low", max_tokens=800)`: `nodegen::own_options` / `node_model_call` / `router_node_model_call`; runtime `own_options(c)` -> `new_chat_model(.., own)`), for agents, their fallback models and LLM routers. `top_p` outside 0..1 is an `issues()` / `problems_of` entry (same text).
* **Model timeout and retries**: every `init_chat_model(..)` the generator writes (`nodegen::model_call`: agents and LLM routers) ends in `**_llm_options()`, a generated
  helper (`LLM_OPTIONS_HELPER`, added only when missing, like `_fmt`) that reads `LLM_TIMEOUT` (seconds, `timeout=`) and `LLM_MAX_RETRIES` (`max_retries=`) from the environment.
  Unset adds nothing (provider defaults); a non-number raises a `ValueError` naming the variable. Design rule: the values live in the Environment table (Add variable ->
  "Model timeout and retries"), never in the code. Providers whose chat class has no `timeout` / `max_retries` field reject them, which is why they are opt-in. Test:
  `runner::tests::model_timeout_and_retries_come_from_the_environment`.
* **Structured answers** (`NodeCfg::answer_fields`: `(name, type, description)`, types `model::ANSWER_TYPES`): the agent gets
  `response_format=_answer_format("<ident>_answer", [..])` (`nodegen::ANSWER_FORMAT_HELPER`, the same text in `relay_run.py`):
  a `ToolStrategy` over a JSON schema, so any tool-calling model can answer; the node returns `result["structured_response"]`
  (a dict) under its output key, whose state type is then `dict` (`all_state_fields`, runtime `fields`). Answer-field checks have
  the same texts in `issues()` and `problems_of` (`runtime::tests::agent_setting_mistakes_read_the_same_in_relay_and_the_runtime`).
  The mock model answers through the bound `*_answer` tool with a placeholder per field.
* **Call limits** (`_call_limits(model, tools)`, `nodegen::CALL_LIMITS_HELPER`, same text in `relay_run.py`): `NodeCfg::max_model_calls` / `max_tool_calls` (0 = `LLM_MAX_MODEL_CALLS` / `LLM_MAX_TOOL_CALLS`, unset = no limit), per agent run; the model limit ends the agent with LangChain's "run limit (n/n)" message, the tool limit refuses further calls. Middleware order: summarising, fallback, clearing, call limits, approval. Test (limits and request options, module and runtime): `runner::tests::call_limits_and_request_options_come_from_the_node_or_the_environment`.
* **Tool options** (`ToolDef::arg_docs` / `reads_state` / `errors_to_model`; `toolparams::options_ui` on both tool editors; files
  and the hash carry them **only when set**, so tools without them, and `tooltpl::SHIPPED`, keep their hashes):
  * `described_params` writes a described parameter as `Annotated[type, "description"]` (`Any` without a type); the runtime
    sets the same annotation on the function after `exec`.
  * A tool that reads the state starts with `state = _state()`; agents with such a tool run inside
    `with _tools_see(state):` (`nodegen::STATE_HELPER`, same text in `relay_run.py`, which wraps every agent call).
    This is a context variable, not LangGraph's `InjectedState`: the agent runs its own graph, whose state is its
    messages. Tool calls in worker threads see it. `toolpkg::from_package` / `relay_run.from_package` keep such tools
    inline, because a packaged copy would have its own unset variable.
  * `errors_to_model`: the generated body is wrapped in `try` / `except Exception as e: return f"error: ..."`
    (`TOOL_ERROR_RETURN`); the runtime wraps the function (`functools.wraps`, so the schema stays).
  * `is_async` (file key `async`, 4.3b): `@tool async def ..`, then `name = _sync_also(name)`. The helper is
    `nodegen::SYNC_ALSO_HELPER`, with the same text in `relay_run.py`. It sets the tool's `func` to a function that
    runs the coroutine with `asyncio.run`, in a worker thread when a loop is running, because agents invoke tools
    synchronously.
    * The runtime builds `async def`, wraps errors with an async wrapper, then `_sync_also(tool(fn))`.
    * Async tools stay inline in Package mode (`toolpkg::from_package` = `relay_run.from_package`).
  * Checks have the same texts in `ToolDef::option_problems` and `relay_run.tool_option_problems`.
  * Tests: `runner::tests::tools_describe_their_parameters_read_the_state_and_return_errors_to_the_model` (module and
    runtime, scripted model) and `toollib::tests::tool_options_round_trip_and_leave_the_hash_of_other_tools_alone`.
* **Model fallback** (`NodeCfg::fallback_models`, model refs; none = `LLM_FALLBACK_MODELS`, comma separated; unset = off):
  `_model_fallback(lambda name: init_chat_model(name, <the agent's options>), [..])` (`nodegen::MODEL_FALLBACK_HELPER`, same
  text in `relay_run.py`, `nodegen::model_call_of`) returns `[ModelFallbackMiddleware(..)]` or `[]`. Fallback models count in
  `model_vars` / `missing_env`. The mock model raises for a model name containing `unavailable`.
* **Approval of tool calls** (`NodeCfg::approve_tools`, a subset of `tools`; inspector "ask first"): `_tool_approval([..])`
  (`nodegen::TOOL_APPROVAL_HELPER`, same text in `relay_run.py`) adds `HumanInTheLoopMiddleware` (approve / edit / reject);
  `needs_checkpointer` (both sides) counts such agents. The interrupt value is LangChain's HITL request, not text:
  `relay_run.is_approval` / `approval_text` (one readable question, shown by the Run tab and the exit-3 error) /
  `approval_answer` (a reply -> `{"decisions": [..]}`: approve / yes / ok, `{"args": {..}}` = edit, a decision list as is,
  anything else = reject with the reply as reason, empty = "not approved") are used by `relay_run.py run` (`--human`) and
  `tools/relay_runner.py` (in-app reply), never written into generated modules. The runtime marks such tools (`metadata`
  `relay_approval`, on a copy) so the mock model calls the first one once. Test (fallback and approval, runtime, module, CLI,
  in-app runner): `runner::tests::a_failing_model_falls_back_and_a_tool_call_waits_for_approval`.
* **Summarising** (`NodeCfg::summarize_after` / `summarize_keep`; 0 = `LLM_SUMMARIZE_AFTER` / `LLM_SUMMARIZE_KEEP`, unset = off /
  LangChain's keep): `_summarization(lambda: <model>, after, keep)` (`nodegen::SUMMARIZATION_HELPER`, same text in `relay_run.py`)
  returns `[_KeepTaskSummarization(model=.., trigger=("tokens", after), keep=("messages", keep), trim_tokens_to_summarize=None)]` or `[]`; the model is built only
  when it is on. The subclass exists because LangChain's default (summarise the last 4000 tokens, starting at a user message) dropped the task without a model call
  once tool results were large: keep all older messages in the summary call, the latest user message verbatim, and an error instead of an empty summary. Middleware order is fixed: `_summarization(..) + _model_fallback(..) + _context_edits(..)` and, with
  approval, `+ _tool_approval(..)`. Test (both features, module and runtime):
  `runner::tests::agents_answer_with_fields_and_long_conversations_are_summarised`.
* `NodeCfg.keep_tool_results` / `clear_after` (agents only; 0 = `LLM_KEEP_TOOL_RESULTS` / `LLM_CLEAR_AFTER`, unset there too = off / LangChain's trigger default): every generated agent gets `middleware=_summarization(..) + _model_fallback(..) + _context_edits(keep, trigger)` (`nodegen::CONTEXT_EDITS_HELPER`, `relay_run._context_edits`: same rule), which returns `[ContextEditingMiddleware(edits=[_ChunkedClearToolUses(..)])]` or `[]`,
  so once the conversation passes `clear_after` (approximate) tokens, older tool results are replaced by a placeholder before each model call. `LLM_CLEAR_TOOL_INPUTS=1` (no node setting) also empties the arguments of the cleared calls (`clear_tool_inputs`; the class also empties Responses API `function_call` blocks). The edit is `_ChunkedClearToolUses` (`nodegen::CHUNKED_CLEAR_HELPER`, the same class as `relay_run.chunked_clear_edit`; a `runtime` test compares them): it clears **in chunks of N**, so between N and 2N recent results stay and the text sent changes only once every N tool results. The plain `ClearToolUsesEdit` changed the middle of the conversation on every call, which defeated the provider's prompt cache (a measured run: 119 calls re-read ~5.7M tokens uncached). Every model call re-sends the whole conversation,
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
   plain LangGraph. After that `import_functional` reads a functional-API module (`decorated`: top-level defs with
   `@task` / `@entrypoint`, `@task(name=..)` naming the task): tasks -> nodes (`infer_kind`), Start -> tasks -> End
   chained by **dynamic** edges in the order of the entrypoint's first call of each, warnings for the form, extra
   entrypoints and tasks never called. No provenance either. Fixture `functional_api.py`; `check_langgraph.py` compares
   the task names (`task.func.__name__`) with Relay's nodes for such modules and checks that their export compiles. Failed opens set `App.open_error`, shown in a modal (not a toast).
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
cargo run -- --export fixtures/x.relay.json            # same for a project: file, folder or manifest
cargo run -- --export-project in.relay.json out_dir    # single file -> project folder
cargo run -- --validate-project dir                    # list what is wrong with a project folder
cargo run -- --check-tools [--library DIR]... PATH...  # linked tools out of date? (--update-tools updates them)
cargo test
cargo clippy --all-targets
python -m venv .venv && .venv/bin/pip install langgraph
.venv/bin/python tools/check_langgraph.py              # needs `cargo build` first
```

**Decision (21 Dec 2026, plan item 4.4): pause, step, breakpoints and retry are IDE-only debugging tools; the runtime will not get them.** `relay_run.py` is for CI/CD and unattended runs, investigated through its log, `--events`, `--output`, the step summary and Langfuse traces (README, "Debugging in Relay, running in CI"; the project README's "Investigating a run" in `ci::readme`). Do not add a control protocol to it.
`tools/relay_run.py`'s `run` command (what CI runs) **ignores pause / step / breakpoints by design**: it calls `build_app(d, ignore_breakpoints=True)` and warns on stderr when a node has pause before / after (nobody is there to continue); only the generated `runner/graph.py` for LangGraph tooling (`ci.rs`) passes `ignore_breakpoints=False`. Pause, step and retry exist only in `tools/relay_runner.py` + `runview.rs` (the in-app run); human input in the runtime ends with exit code 3.
**Durable checkpoints** (`CHECKPOINT_URL`): `_checkpointer(needed)` (`nodegen::CHECKPOINTER_HELPER`, the same text in `relay_run.py`, a `runtime` test compares them) returns an in-memory saver when the variable is unset and the graph needs one (`needs_checkpointer`), none when it needs none, `InMemorySaver` for `memory`, `SqliteSaver` for `sqlite:PATH` / `*.db`, `PostgresSaver` (`setup()` on start) for `postgresql://`; a missing package is an `ImportError` naming it, any other value a `ValueError` that names the scheme only (the URL may carry a password; the preset marks it secret). Generated modules always compile with `checkpointer=_checkpointer(True|False)`; `relay_run.py run` takes `--thread-id` (default: a new uuid per run when the store is durable, printed as `thread id: ..`; `"relay"` otherwise) and `--resume` (`resume_command`: answers open questions through `--human`, or continues a run stopped between steps; refused without a durable store, without `--thread-id`, for an unknown or finished thread); the exit-3 message gives the resume command. **`tools/relay_runner.py` removes `CHECKPOINT_URL` before anything runs**, so Relay's own runs never write checkpoints (rule below). Tests: `runner::tests::the_checkpointer_comes_from_checkpoint_url`, `a_run_stopped_for_human_input_is_resumed_by_another_process` (its resume part needs `langgraph-checkpoint-sqlite` and is skipped without it).

`--dump` output is tab separated: `name`, `node <ident> <kind>`, `edge <from> <to> <static|join|dynamic|conditional>`
(routers are flattened to `source -> destination`), `warn <message>`.

Visual verification without a display (Linux): run under `Xvfb` with `LIBGL_ALWAYS_SOFTWARE=1`,
take a screenshot with ImageMagick `import -window root out.png`, and simulate input with
python-xlib's XTEST extension (`Xlib.ext.xtest.fake_input`; wheel = buttons 4/5). Screens are 1440x920.

When you add an importer feature: add a fixture in `fixtures/`, an `include_str!` test in
`importer.rs`, and confirm with `tools/check_langgraph.py` that real LangGraph agrees.

Running: `runview::start_run` validates (`issues()`), writes what runs and spawns the runner. **A graph built in Relay is run by the runtime**
(`tools/relay_run.py`, the file CI runs): `write_module` writes the workflow on screen (unsaved edits included) as a project folder in
`<runtime_dir>/run/<slug>/` (`safefs::runtime_dir`, `projectdir::to_files`) plus `relay_app.py`, two lines that call `relay_run.build_app(load_definition(..))`; the run log
has a "Runtime" line saying so (and when the folder's own `runner/relay_run.py` is another version). Imported graphs run their own code (next to the source).
`RELAY_RUN_MODE=codegen` in the environment Relay starts in brings back the generated module for built graphs (a way out, and what `export::langgraph_python` still serves for
"Python module (.py)"). `tools/relay_runner.py` keeps only the GUI protocol (events, pause / step / retry, stdin) and **imports the tracer, the offline model, the Responses API switch and Langfuse from
`relay_run.py`**, which `runner::script_path` writes next to it; `relay_run.emit` is replaced by the runner's `emit`. There is one copy of those: change them in `relay_run.py` (and bump `RUNTIME_VERSION`).
The runner's module name for the runtime is the same in the process, so an in-app run always uses Relay's own copy of the runtime, never the folder's. The runner protocol (events `start`, `update`,
`interrupt`, `breakpoint`, `checkpoint`, `paused`, `restart`, `done`, `error` and the detail events; replies as one line on stdin) is documented at the top of
`tools/relay_runner.py`, except `llm_token` and `custom` (see "Streamed replies" and "Custom events" above). `--mock` replaces `init_chat_model` with an offline fake: an LLM router picks its
first route. Never run workflow code inside the editor process.

**Custom events (4.3d)**: the runner and `relay_run.py run` stream `custom` mode and call `relay_run.custom_event(chunk)`,
which emits `{event: "custom", data}`. `get_stream_writer` is in the runtime's `exec_namespace` and an `IMPORTS` entry.
`apply_event` writes an `event · …` Info line, attributed to the single running node (`activity`), else to none; unlike
`llm_token` it is **saved** (it goes through `ingest`). Tests: `runtime::tests::a_node_can_publish_custom_events_in_the_runtime_and_the_generated_module`,
`runner::tests::custom_events_of_a_node_reach_the_in_app_runner`, `runview::tests::custom_events_show_under_the_running_node_and_replay_from_a_saved_run`.
**Streamed replies (4.3a)**:
* `relay_runner.py` adds LangGraph's `messages` stream mode, unless `RELAY_STREAM_TOKENS=0`. That makes models stream; the
  loop ignores those chunks.
* The tracer's `on_llm_new_token` batches pieces (12 characters or a newline) into `llm_token {node, text}` events.
* `RunState::streaming` holds each node's text so far: re-scrubbed as a whole after every piece, the last `STREAM_KEEP`
  characters kept. `llm_start` / `llm_end` / `llm_error` and `reset` clear it.
* `runlog::live_reply` draws it under a running group.
* `ingest` does **not** record `llm_token`: saved runs keep the `llm_end` answer only.
* The mock streams its answer in 4-character pieces (`MockChat._stream`).
* `relay_run.py run` and generated modules never stream.
* Tests: `runner::tests::runs_the_authoring_demo_with_a_mock_model_and_human_reply` (pieces before `llm_end`, and none with
  the variable at 0) and `runview::tests::a_streamed_reply_shows_while_it_arrives_and_is_not_saved`.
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
**Text sizes in events:** the tracer clips prompts, replies, tool input and output by `relay_run._event_chars`: `RELAY_EVENT_CHARS` (0 = whole), unset = 600 (system / user prompts 20 000), so CI logs stay small. `runview::run_env` sets 0 for Relay's runs unless the Environment sets it. Anything that draws a log text must cut it itself (`runlog::block`, `activity::block`).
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
digits and spacing, within the latest 8 calls): a hint at `LOOP_ALERT_AT` (4), and at `loop_stop` (Settings > Run, saved as `Config::loop_stop`) `stop_why` makes `poll` end the run. `runlog::alert` also reports a model call waiting far
longer than the average (`stalled_model_call`) and a node whose **prompt cache stopped matching** (`RunState::cache_collapse`: its latest 3 calls each read 20k+ tokens with under 20% cached after an earlier call of it was at least half cached; `NodeStats::recent_cache`).
Cache and size figures: `llm_end` carries `cached_tokens` also when 0 and `cleared` (old tool results context editing replaced in what was sent, counted by the tracer from the placeholder); a model line's title shows "N% cached" and "N old tool results cleared";
`tool_end` carries `chars` (size of the whole result) and `truncated`, shown as "12.3k chars, start shown"; `meta.json` has `tokens_cached`; the Input tokens tile shows the cached share. `RunState::rail` lists the workflow's nodes with their state; `node_filter` limits the
log to one of them. **Responses API option** (Run tab -> Options, `RunState::responses_api`, remembered in the tab's profile, as Mock / Live is): `start_run` adds `RELAY_OPENAI_RESPONSES=1`
to the spawn environment only (it is not one of the user's variables and stays out of the log's variable list); `relay_runner.py`
`install_responses_api` then wraps `init_chat_model` so OpenAI / Azure OpenAI models get `use_responses_api=True` unless the code sets it.
Live runs only; models built another way (`ChatOpenAI(...)` directly) are not touched, and generated code stays free of it.
**Pause and retry** (`relay_runner.py`, `runview.rs`): the runner streams LangGraph's `checkpoints` mode (a checkpointer is injected with `app.checkpointer = InMemorySaver()` when the graph has none; `RELAY_CHECKPOINTS=0` or a LangGraph without that mode turns it off, and the `start` event says `controls`). Stdin lines starting with U+001E are JSON control commands (`pause`, `resume{step}`, `retry{checkpoint, step, env}`); every other line is a reply (`Handle::reply` strips U+001E). A `Control` thread reads stdin so `pause` works while a node runs; the main thread holds *between* steps: at each new checkpoint with a `next` it emits `checkpoint` and, when held, `paused{next, state}` and waits for `resume`. `--step` starts held, `--serve` keeps the process alive after `done` / `error` and waits for `retry` (the app always passes `--serve`; the Rust tests that use `Handle::spawn` do not, so the process exits). A retry re-imports the module (`load_module`), gives the new graph the old checkpointer, emits `restart{state}` and streams `None` from the checkpoint's config (a fork; `get_state` always asks for the thread's newest checkpoint, not the forked one). Rust side: a `paused` event sets `RunState::paused` with status `Waiting` (so the band, reply box and status are the breakpoint ones), `pause_now` / `go_on` send the commands and write notes (`note` + `resume`, so saved runs replay them), `LogGroup::checkpoint` is the checkpoint announced for the node before its `node_start`, `RunState::retry_ok` (refreshed by `poll`) says the process is alive and the run ended without Stop. `App::retry_from` writes the module again, builds a *new* `RunState` (settings, scrubber rebuilt, the handle moved over), starts a new `Recorder` and sends `retry`; `write_module`, `run_env` and `open_recorder` are shared with `start_run`. A retry shows only what ran from the checkpoint on; the earlier steps are in the run it continued (History / Compare). Never persist checkpoints to disk: they hold raw state that the scrubber has not seen. `Handle::spawn_with` takes extra runner flags; `script_path` writes the script atomically because tests and tabs start runners in parallel. Tests: `runner::tests` (real Python: pause, step, retry), `runview::tests`, `runlog::tests`, `app::smoke_tests::a_real_run_pauses_before_each_step_and_a_node_can_be_retried_afterwards`.
Tokens are always shown through `runlog::tokens` (`65.3k`, `1.7M`). The Node library and the inspector are drawn on the Graph tab only; on the
Run tab the status bar shows `status_line` (the tab row always shows `short_status`), on State & tools it shows neither Grid / Snap nor run status. `tool_start` / `tool_end` / `tool_error` carry the LangChain run `id`; `RunState::pending` queues each start under it (first-in-first-out per node and tool when an older runner sends none), so parallel calls to one tool keep their own input. All detail events are optional: an older runner or
a missing field changes nothing. Every event carries `t` (seconds on the runner's clock, set in `emit`): `RunState::event_time` uses it, so log
lines and node durations show when the work happened, not when a frame read the pipe (a hidden window or a sleeping Mac used to show 0 s nodes). Add new event kinds there, with a test feeding JSON lines to `apply_event`.

Tracing: `relay_runner.py` adds `langfuse.langchain.CallbackHandler` to the run `config["callbacks"]` when both
`LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` are in the environment (`RELAY_LANGFUSE=0` disables it), and calls
`get_client().flush()` after the last event (the process is short-lived). It degrades to a stderr message if the
package is missing, never to a failed run. The same rule lives in `env::tracing` (UI status line in State & tools
-> Observability and the Run tab): keep the two in step. The tests use a fake `langfuse` package on PYTHONPATH.
Generated/exported code is deliberately free of Langfuse code.

### Testing rules of thumb

* Tests that write files use a folder under `std::env::temp_dir()` named with `std::process::id()` (`relay-test-<what>-<pid>`), never a fixed name: two `cargo test` runs at once (a second terminal, an IDE) otherwise delete each other's folder.
* Tests live next to the code (`#[cfg(test)] mod tests`). `importer.rs` tests double as end-to-end
  tests (import -> edit -> export -> re-import).
* Router/edit scenarios build a graph from a fixture, mutate through the `Graph` API, call
  `export::patch`, and assert on the text **and** re-import it.
* Never fix an importer bug by special-casing a fixture; generalise the parser behaviour.

## 7. UI conventions and egui 0.38 gotchas

* Layout constants are in `app.rs`: `TOPBAR_H=64`, `TABS_H=54`, `STATUS_H=34`, `DOCTABS_H=38`, `LIBRARY_W=248`,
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
* `App.unsaved` becomes true on edits (`mark_dirty`, node drags) and is cleared by Save (and by a reload from
  disk); **Export never clears it**, as the exported module is not the workflow. Closing a tab with it set asks first, and
  the folder watcher asks instead of reloading. `last_edit` drives the fake autosave label and groups edits for undo.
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
* Document tabs cannot be reordered by dragging, and closing the window does not prompt about unsaved tabs.
  Undo / redo covers the graph only (not the run, settings, profiles or the tool library) and is not saved with the project. See `docs/LANGGRAPH_CAPABILITIES.md` section 3 for what is next (guardrails and PII redaction, project templates,
  `max_concurrency`, long-term memory, input / output / context schemas, time travel, auto-layout).
* Agent handoffs are not drawn on the canvas (the inspector lists them; an import of the exported code shows them dashed).
* Only Relay's own map router form is read back as a map router; hand-written `Send` code imports as dashed dynamic edges (display-only, never exported).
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
