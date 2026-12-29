# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 29 December 2026.

`docs/agents/gaps.md` describes limits of the current behaviour.

## 1. Do first: protect and check what exists

### P69. Install 0.1.1 from its installer
* **Why:** the update step was run against v0.1.1 and opened its installer, but nobody has gone through the installer yet, or
  clicked *Update to …* in the window (the step was started from code).
* **What:** install the `.pkg` of v0.1.1 on a Mac (it asks for the administrator's password); the app must open. Click
  *Update to …* once at the next release.
* **Where:** `build_production.sh` (`package_pkg`), `src/update.rs`.

### P70. `git_diff` answers "(no changes)" for a new file with Apple's git
* **Why:** git 2.54.0, which macOS ships as `/usr/bin/git`, ignores `git add -N -- <file>` when exclude patterns come with it. An agent
  that asks for `paths=[...]` of a file git does not track yet is told that nothing changed. Without `paths` it works. Git 2.56.1
  and 2.98 are not affected.
* **What:** leave the exclude patterns out of that `add` (the index is a throw-away copy, and the diff after it has them), then
  append a revision to `SHIPPED`. `tooltpl/check.py` fails today when `/usr/bin/git` comes first in `PATH`.
* **Where:** `src/tooltpl/git_diff.py`, `src/tooltpl.rs`.

### P71. Python 3.10 no longer works with the default packages
* **Why:** `tools/requirements.txt` asks for `langchain>=1.5`, which needs Python 3.11, so installing it in a new project fails
  on 3.10. The docs, the settings page and the version check of `venv.rs` still say 3.10.
* **What:** decide: raise the minimum to 3.11 everywhere, or lower the package limits. The tests run on 3.11 and 3.13.
* **Where:** `tools/requirements.txt`, `src/venv.rs`, `src/settings_tab.rs`, `README.md`, `docs/guide/install.md`,
  `docs/guide/settings.md`, `docs/USER_FEATURES.md`.

### P4. Try the new features in the running app
* **Why:** they are tested headlessly only; layout and wording have not been seen.
* **What:** Model and Tool node blocks, their inspector panels and library cards; the Guardrails section; *keeping at
  most N messages*; the arrows and dots that used to draw as empty boxes (tested against the fonts, not seen); *Expand
  into a loop* and the loop's own options; the Approve / Reject buttons of the chat; dragging, hiding and showing the
  library and inspector. In the Run viewer: the timeline's *Output tokens* and *Cache hit* headings, the run flow's curves and
  arrows (needs a run with several passes), and, with the Langfuse source, the page layout, the *Profile* list, the loading
  spinner and the trace link. The newer settings: a Tool node that picks the way, *What each run receives*, the router's
  several-branches and task fields, tool writes / artifact / classes, the MCP checkboxes and **List tools**, *Choose
  file…* and double-click for subgraphs, step lines in the run log, and the dashed goto / handoff lines. Run a drawn loop with a real model and tool (no real provider call has been made by any test).
* **Where:** `src/inspector.rs` (`model_form`, `tool_node_form`, `guardrails`), `src/library.rs`, `src/canvas.rs`, `src/rundash/`.

### P45. Search trademark registers for "Graphelier"
* **Why:** the app was renamed once because its first name was taken. For the new name only software was looked for, not
  registered trademarks, and another rename gets harder once a release is out.
* **What:** search the registers of the countries that matter, at least India, the EU and the US.
* **Where:** outside the code; `docs/RENAME_PLAN.md`.

## 2. Unverified paths

### P5. Postgres checkpoints
* **Why:** `CHECKPOINT_URL=postgresql://…` is documented but has never run.
* **What:** run the resume test with `GRELAY_TEST_POSTGRES_URL` set. Needs a Postgres server and two packages.
* **Where:** resume test in `src/runner.rs`; `_checkpointer` in `src/nodegen.rs` and `tools/graphelier_run.py`.

### P6. LangGraph Server: `dev` and `build`
* **Why:** neither has been run. A built image may leave out `graphelier.workflow.json`, which is outside the one dependency
  folder (`./runner`), so the server would fail to load the graph.
* **What:** install `langgraph-cli`, run both, fix the generated `langgraph.json`. Then decide on auth, store and
  durable checkpointer settings.
* **Where:** `src/ci.rs`, `runner/graph.py` as written by it.

### P40. Appearance on real systems
* **Why:** Light / Dark / Auto was checked headlessly and, for dark only, in the running app on macOS.
* **What:** with *Auto* chosen, switch the system appearance while Graphelier runs, also after having forced Light or Dark;
  try Windows and Linux (window title bar, menus, tooltips).
* **Where:** `theme::apply` in `src/theme.rs`.

## 3. Gaps in built features

### P7. Guardrails: what is still not covered
* **Why:** some places can still hold personal data.
* **What:** state keys a run was given (and the request typed in the Run tab, saved as typed), LangSmith traces, text the
  user's own code prints, and routers with no setting of their own. Decide whether to redact input on entry. No way to
  add your own middleware.
* **Where:** `GUARDRAILS_HELPER` in `src/nodegen.rs` and `tools/graphelier_run.py`, `src/runview.rs`, `src/scrub.rs`.

### P8. Trim history by token count
* **Why:** only a message count is offered. Also, a node beside another history writer never trims; trimming there
  would need a reducer that accepts removing an already removed message.
* **What:** a token limit for `_trim_history`.
* **Where:** `TRIM_HISTORY_HELPER` in `src/nodegen.rs`, `tools/graphelier_run.py`, `src/inspector.rs`.

### P30. MCP: no OAuth, no sampling
* **Why:** servers that need a sign-in flow, or that ask the client's model for text, do not work.
* **What:** OAuth for http servers, sampling. Also reopen a kept session after the server dies.
* **Where:** `src/mcp.rs`, MCP helpers in `src/nodegen.rs` and `tools/graphelier_run.py`.

### P34. Hand-written `Send` / `Command` in imported code
* **Why:** it imports as dashed, display-only edges and cannot be edited in Graphelier (graphs built in Graphelier can use a Tool
  node that picks the way).
* **What:** editing an imported function's body, or reading such code back into settings.
* **Where:** `src/importer.rs`, `src/export.rs`, `src/inspector.rs`.

### P35. Functional API is import-only
* **Why:** such workflows are a read-only picture.
* **What:** authoring and writing back. The picture also misses `match` blocks and calls made through helper functions.
* **Where:** `src/importer.rs` (`Flow`), `src/export.rs`.

### P46. Paths built but not run
* **Why:** tests did not cover them.
* **What:** the Redis node cache (`CACHE_URL=redis://`); a tool returning content blocks (a `-> list` return); tool
  choice, parallel tool calls, provider arguments and multi-route / task routers against a real provider.
* **Where:** `CACHE_HELPER`, `tool_def`, `ASK_ROUTE_HELPER` in `src/nodegen.rs`.

### P55. Compare changes of a single-file workflow
* **Why:** with unsaved changes, an outside edit of a `*.graphelier.json` offers only one side or the other; a project folder has
  **Review changes…**.
* **What:** compare through `projectdir::to_files` of both versions (prompts and code are single long lines in the file
  itself), then `from_files`. Decide what happens to names a folder does not accept (`imported_graphs_and_duplicate_names…`).
* **Where:** `src/folder.rs` (`open_merge`, `apply_merge`).

### P37. No OpenTelemetry
* **Why:** only Langfuse (and LangSmith through its own variables) can receive traces.
* **What:** an opt-in, environment-driven OpenTelemetry hook.
* **Where:** `env::tracing`, `tools/graphelier_runner.py`, `tools/graphelier_run.py`, `src/export.rs`.

### P43. Agent tools: what the scan fixes did not try
* **Why:** the Windows branches (folder lock, `taskkill`) have never run. The Windows program compiles on GitHub, but nobody
  has started it.
* **What:** run `check.py`'s tools on Windows.
* **Where:** `src/tooltpl/lock.py`, `run_shell.py`, `BASH_CODE` in `src/model.rs`.

### P47. App icon outside the running window
* **Why:** the icon follows the appearance only in the window, the Dock and the top bar.
* **What:** embed an icon in the Windows `.exe` (needs a resource step); ship a `.desktop` file and icon for Linux
  (Wayland shows none without it). macOS Cmd+Tab keeps the dark launch icon: changing it needs
  `setApplicationIconImage`, which is `unsafe`. The Dock switch with the appearance is not tried on Windows or Linux.
* **Where:** `src/appicon.rs`, `build_production.sh`, `assets/icon/`.

## 4. Documentation

### P13. Check documents against behaviour
* **Why:** the user guides were rewritten and checked against the code on 28 December 2026; two sources behind them were not.
* **What:** Part 2 of `docs/USER_FEATURES.md` was condensed from the README without trying the features again;
  `docs/agents/` was only spot checked. Verify one area at a time and add what was verified.
* **Where:** `docs/USER_FEATURES.md`, `docs/agents/`.

### P52. "Exports byte-identically" is not true for every import
* **Why:** `AGENTS.md` (Hard rules) and `docs/USER_FEATURES.md` say an untouched import exports byte for byte. Of the 18
  samples in `fixtures/`, 11 do. `chained.py` and `function_builder.py` get their wiring rewritten, three get the graph
  appended as `graphelier_app`, and two (functional API, custom workflow object) are regenerated. The graphs are equal.
* **What:** decide whether to fix the export or the wording. `docs/guide/import-export.md` describes today's behaviour.
* **Where:** `src/export.rs`, `AGENTS.md`, `docs/USER_FEATURES.md`.

### P65. Environment presets leave out most documented variables
* **Why:** `AGENTS.md` (Configuration) says every knob is listed in `env::PRESETS`. 21 of the 43 `GRELAY_*` variables in
  `docs/reference/environment.md` are not, among them `GRELAY_MOCK_LLM`, `GRELAY_CHECKPOINTS`, `GRELAY_STREAM_TOKENS`,
  `GRELAY_RUN_MODE`, `GRELAY_OPENAI_RESPONSES` and `GRELAY_EVENT_CHARS`. They work; they just cannot be found in the app.
* **What:** add them to `env::PRESETS` (the settings page) or decide which are meant to stay hidden, and say so in the docs.
* **Where:** `src/env.rs`, `docs/reference/environment.md`.

### P66. `validate` makes a normal runtime number look like a mismatch
* **Why:** `graphelier_run.py validate` prints `runtime 55 (this runner: 56)`, also for a project just created and in the first
  step of the Quick start. Nothing is wrong: 55 is the *oldest* runner the project works with, written on purpose
  (`needed_runtime`) so that older runners keep working. The text does not say so, and the troubleshooting page wrongly
  explains it as an outdated runner.
* **What:** say "needs runtime 55 or newer (this runner: 56)", and correct the troubleshooting page. Do not raise the number
  or re-export the example.
* **Where:** `tools/graphelier_run.py` (`cmd_validate`), `docs/guide/troubleshooting.md`.

### P67. Minimum Rust version is 1.96, not 1.95; the minimums are not pinned in the code
* **Why:** the README asked for Rust 1.95. With Rust 1.95.0, `cargo build --release` fails: `parlance` 0.1.2 (pulled in
  by `eframe` through `fontique`) requires rustc 1.96. With 1.96.0 the release build passes. The runner runs on Python
  3.10.22 and 3.13.18 in clean venvs. `Cargo.toml` sets no `rust-version`, and `release.yml` uses whatever Rust the
  runner has.
* **What:** the docs now say Rust 1.96 and Python 3.10. Pin `rust-version = "1.96"` in `Cargo.toml` (or lower the minimum by
  pinning `parlance` lower in `Cargo.lock`). `tests.yml` runs the tests with Rust 1.96.0; keep the two equal. For Python see P71.
* **Where:** `Cargo.toml`, `Cargo.lock`, `README.md`, `docs/guide/install.md`, `docs/guide/settings.md`.

### P68. Messages name a menu item that does not exist
* **Why:** a project with an older runner stops with `… update the runner (Graphelier: Export > Update runner)`, and the app's
  own notes about an old or missing runner say the same. The menu item is **Export > Save and update runner in …/**.
* **What:** use the real label in all five places, and in `docs/USER_FEATURES.md`.
* **Where:** `tools/graphelier_run.py` (line 318), `src/folder.rs` (lines 365 and 368), `src/runview.rs` (lines 1666 and 1667),
  `docs/USER_FEATURES.md`.

## 5. Feature backlog

Larger items, not started unless said.

| Id | What | Why | Where | Done when |
| --- | --- | --- | --- | --- |
| P14 | Input, output and context schemas | State is only `TypedDict`; a run cannot limit what it accepts or returns | `src/model.rs`, `src/settings_view.rs`, `src/nodegen.rs`, `tools/graphelier_run.py`, schema | A run returns only the output keys; a node and a tool read a context value; private keys stay internal. |
| P15 | Long-term memory (`BaseStore`) | Nothing is remembered across threads | same, plus `src/inspector.rs` | A value put in one run is read in another; exported module and runtime agree. |
| P16 | Multiple interrupts, editing state before resume | One `interrupt()` per node, no review or edit | `src/inspector.rs`, `src/nodegen.rs`, `src/runview.rs` | Two concurrent interrupts are resumed by id or order, in the app and the runtime. |
| P17 | Fork a saved run from an earlier step | Retry works only while the run's process lives | `src/history.rs`, `src/runview.rs`, `src/runpanes.rs` | A saved run is reopened, forked from an earlier step with edited state, and finishes. Saved checkpoints hold raw state, so the no-checkpoints-on-disk rule must be settled first. |
| P18 | Import `match` / dict-lookup / helper routers, f-strings, comprehensions | They become opaque rules or are skipped | `src/importer.rs` | Each pattern has a fixture and test, `check_langgraph.py` passes, untouched imports stay byte-identical. |
| P19 | `max_concurrency` setting | Parallel branches cannot be capped | `src/model.rs`, `src/settings_view.rs`, runners | — |
| P20 | Project templates (supervisor, RAG, reflection loop) | Common shapes are built by hand | New dialog, `fixtures/` or `workflows/` | — |
| P49 | Better auto-arrange and edge routing (`docs/AUTO_LAYOUT_DESIGN.md`) | Phases 1 to 3 are done, and of phase 4 the simple cards, tighter fit, the direction offer and folding of long chains (not those with a loop beside them), arranging only the selection and "back to X" tags (not for short returns, so a supervisor's workers keep their lines). Left: branch labels are still tiny when zoomed out; "asks" and handoff lines are not routed round cards | `src/layout.rs`, `src/canvas.rs`, `src/route.rs` | On the sample graphs no line is behind a card and no unrelated lines lie on each other, checked by tests. |
| P23 | Edge waypoints (dragging an edge to re-route it) | Routes are automatic and can cross cards | `src/canvas.rs`, `src/model.rs`, project files | — |
| P56 | Evaluations: run a workflow against a file of test cases and score each answer | Runs can be compared only two at a time and by eye, so a prompt or model change cannot be checked over many inputs. LangSmith Studio and Langflow have this | `tools/graphelier_run.py` (new command), `src/runreport.rs`, `src/runpanes.rs`, `src/ci.rs`, project files | A case file in the project runs in the app and in CI, mock or live, with simple checks (equals, contains, a Python check); the result is a pass count that can be compared with an earlier one, and a failed case fails the CI job. |
| P57 | Downloads that install without building | The README asks for Rust and a source build. A tag now builds macOS (Apple silicon) and Windows, v0.1.1 is the latest release, with a macOS `.pkg` installer. Left: the README does not mention the downloads; the macOS app and its installer are not notarised and the Windows program is not signed, so all get a warning on opening; Windows has no installer; and there is no Linux or Intel Mac build. Needs an Apple Developer ID; best after P69 | `release.yml`, `build_production.sh` (`package_app`), `docs/building.md`, `README.md` | A notarised macOS app and a Linux archive can be downloaded from the release page and opened without Rust, and the README says how. The Windows archive has been started once on a real Windows computer (P43), or is marked untested. |
| P58 | AI help to create or change a workflow from a description | Every block is placed and filled in by hand; LangSmith Studio and LangConfig draft agents from a description | New module, `src/projectdir.rs`, `schemas/`, `src/app.rs` | A description gives a proposed graph that passes validation and is shown as a change to accept or reject, with undo; model settings come from `LLM_*`; no secret value is sent. |
| P59 | VS Code integration | Graphelier is a separate window, while the LangGraph debuggers (GraphLoupe, VizLang) work beside the code | `src/inspector.rs`, `src/importer.rs` (source lines), `src/main.rs`; a small extension in its own folder | Decide the scope first. Smallest useful step: open a node's source at its line in the user's editor, and open the current `.py` in Graphelier from the editor. |
| P60 | Image and file input | Prompts are text only (`HumanMessage(prompt)`), and the chat has no attachments | `src/nodegen.rs`, `tools/graphelier_run.py`, `src/inspector.rs`, `src/runchat.rs`, `src/history.rs` | A file picked in the chat reaches a model that accepts it, in the app, the runtime and the exported module; saved runs keep a reference, not the content. |
| P61 | Document search (RAG) without writing it by hand | There is no ready-made retrieval tool; the RAG template of P20 would need one | `src/tooltpl/`, `src/tooltpl.rs`, `tools/graphelier_run.py` | A tool template searches a folder of documents, the embedding model comes from the environment, and an agent answers from it. |
| P62 | Decide: cost estimate of a run | Tokens are shown but no money, on purpose: prices change too often to keep right (`docs/agents/running.md`). LangConfig shows costs | `src/runlog.rs` (`kpis`), `src/env.rs`, `docs/reference/environment.md` | Decided. If yes, the user gives the prices through the environment, nothing is built in, and without them no cost is shown. |
| P63 | Workflow title under the canvas buttons | With Large text, or in a small window, a long workflow title runs under *Align to grid* (seen with WeatherHelper at Large). `ui_tests::no_screen_paints_text_over_text` leaves the canvas out, so it does not notice | `src/canvas.rs`, `src/ui_tests.rs` | The title is shortened before the buttons, and the layout test covers it. |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons are
stand-ins. See `docs/agents/gaps.md`.
