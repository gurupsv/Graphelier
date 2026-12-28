# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 23 December 2026.

`docs/agents/gaps.md` describes limits of the current behaviour.

## 1. Do first: protect and check what exists

### P2. Add a git remote and push
* **Why:** the repository has no remote, so `main` has no backup.
* **What:** `git remote add origin <url>`, then `git push -u origin main`. Needs the repository URL.
* **Where:** git configuration.

### P3. Add CI
* **Why:** tests, clippy and the two check scripts run only when someone remembers. Python-dependent tests skip
  silently without their packages, so a green run can prove less than it seems.
* **What:** a workflow running `cargo test`, `cargo clippy --all-targets`, `tools/check_langgraph.py` and
  `tools/check_authoring.py`, with `langgraph`, `langchain` and `langgraph-checkpoint-sqlite` installed. Needs P2.
* **Where:** new `.github/workflows/`.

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

### P45. Rename Relay to Graphelier
* **Why:** another app already uses the name Relay. Graphelier is the chosen replacement; no code has been renamed, and
  trademark registers have not been searched.
* **What:** revise `docs/RENAME_PLAN.md` (written for "Flowright", not committed) for Graphelier, then carry it out. Keep
  existing projects, settings and previously exported files opening.
* **Where:** the whole repository; `docs/RENAME_PLAN.md` lists the places.

### P48. A Run viewer test fails now and then
* **Why:** `the_run_viewer_asks_langfuse_when_it_is_the_source_and_says_why_it_cannot` has failed in two full
  `cargo test` runs and passed when run again, so a red run may mean nothing.
* **What:** find the cause. Likely: it waits 3 s for the error text, too short when the whole suite loads the machine
  (not confirmed).
* **Where:** `src/app.rs`, smoke tests.

### P56. Tests leave folders in the system temp folder
* **Why:** each full `cargo test` leaves 28 `relay-…` folders (2.4 MB), and nothing removes them. Thousands had piled up on
  one machine and made a `git_diff` check fail (the tool no longer minds).
* **What:** remove the folder at the end of each test, also when it fails (a guard that deletes on drop). To list them,
  run the tests with `TMPDIR` set to an empty folder.
* **Where:** mostly tests in `src/runner.rs` and `src/runtime.rs`.

### P50. Retry mid-answer errors outside agents
* **Why:** `_stream_retry` covers agents only. An LLM step, a router, a drawn loop's Model node and the summarising call
  still fail on one error sent mid-stream, unless the node has *Retry attempts*.
* **What:** send those calls through the same retry.
* **Where:** `src/nodegen.rs` (`STREAM_RETRY_HELPER`, `MODEL_STEP_HELPER`) and `tools/relay_run.py`.

## 2. Unverified paths

### P5. Postgres checkpoints
* **Why:** `CHECKPOINT_URL=postgresql://…` is documented but has never run.
* **What:** run the resume test with `RELAY_TEST_POSTGRES_URL` set. Needs a Postgres server and two packages.
* **Where:** resume test in `src/runner.rs`; `_checkpointer` in `src/nodegen.rs` and `tools/relay_run.py`.

### P6. LangGraph Server: `dev` and `build`
* **Why:** neither has been run. A built image may leave out `relay.workflow.json`, which is outside the one dependency
  folder (`./runner`), so the server would fail to load the graph.
* **What:** install `langgraph-cli`, run both, fix the generated `langgraph.json`. Then decide on auth, store and
  durable checkpointer settings.
* **Where:** `src/ci.rs`, `runner/graph.py` as written by it.

### P40. Appearance on real systems
* **Why:** Light / Dark / Auto was checked headlessly and, for dark only, in the running app on macOS.
* **What:** with *Auto* chosen, switch the system appearance while Relay runs, also after having forced Light or Dark;
  try Windows and Linux (window title bar, menus, tooltips).
* **Where:** `theme::apply` in `src/theme.rs`.

## 3. Gaps in built features

### P7. Guardrails: what is still not covered
* **Why:** some places can still hold personal data.
* **What:** state keys a run was given (and the request typed in the Run tab, saved as typed), LangSmith traces, text the
  user's own code prints, and routers with no setting of their own. Decide whether to redact input on entry. No way to
  add your own middleware.
* **Where:** `GUARDRAILS_HELPER` in `src/nodegen.rs` and `tools/relay_run.py`, `src/runview.rs`, `src/scrub.rs`.

### P8. Trim history by token count
* **Why:** only a message count is offered. Also, a node beside another history writer never trims; trimming there
  would need a reducer that accepts removing an already removed message.
* **What:** a token limit for `_trim_history`.
* **Where:** `TRIM_HISTORY_HELPER` in `src/nodegen.rs`, `tools/relay_run.py`, `src/inspector.rs`.

### P30. MCP: no OAuth, no sampling
* **Why:** servers that need a sign-in flow, or that ask the client's model for text, do not work.
* **What:** OAuth for http servers, sampling. Also reopen a kept session after the server dies.
* **Where:** `src/mcp.rs`, MCP helpers in `src/nodegen.rs` and `tools/relay_run.py`.

### P34. Hand-written `Send` / `Command` in imported code
* **Why:** it imports as dashed, display-only edges and cannot be edited in Relay (graphs built in Relay can use a Tool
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

### P53. Import can take a method for a node's function
* **Why:** the importer finds a node's function by its name alone and takes the first `def` with that name, so a method or
  an inner function of the same name higher up in the file wins: the node gets the wrong kind, code and description. It
  also hits Relay's own exports, whose helpers have inner functions such as `count`, `setting` and `wait`.
* **What:** prefer a module-level `def`; use a method only for `self.name` or `obj.name`. Add a fixture and a test.
* **Where:** `find_def` and `collect_defs` in `src/importer.rs`.

### P55. Compare changes of a single-file workflow
* **Why:** with unsaved changes, an outside edit of a `*.relay.json` offers only one side or the other; a project folder has
  **Review changes…**.
* **What:** compare through `projectdir::to_files` of both versions (prompts and code are single long lines in the file
  itself), then `from_files`. Decide what happens to names a folder does not accept (`imported_graphs_and_duplicate_names…`).
* **Where:** `src/folder.rs` (`open_merge`, `apply_merge`).

### P37. No OpenTelemetry
* **Why:** only Langfuse (and LangSmith through its own variables) can receive traces.
* **What:** an opt-in, environment-driven OpenTelemetry hook.
* **Where:** `env::tracing`, `tools/relay_runner.py`, `tools/relay_run.py`, `src/export.rs`.

### P43. Agent tools: what the scan fixes did not try
* **Why:** the Windows branches (folder lock, `taskkill`) have never run.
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
* **Why:** user documentation will be generated from `docs/USER_FEATURES.md`.
* **What:** its Part 2 was condensed from the README without trying the features again; `docs/agents/` was only spot
  checked. Verify one area at a time and add what was verified.
* **Where:** `docs/USER_FEATURES.md`, `docs/agents/`.

### P52. "Exports byte-identically" is not true for every import
* **Why:** `AGENTS.md` (Hard rules) and `docs/USER_FEATURES.md` say an untouched import exports byte for byte. Of the 17
  samples in `fixtures/`, 10 do. `chained.py` and `function_builder.py` get their wiring rewritten, three get the graph
  appended as `relay_app`, and two (functional API, custom workflow object) are regenerated. The graphs are equal.
* **What:** decide whether to fix the export or the wording. `docs/guide/import-export.md` describes today's behaviour.
* **Where:** `src/export.rs`, `AGENTS.md`, `docs/USER_FEATURES.md`.

## 5. Feature backlog

Larger items, not started unless said.

| Id | What | Why | Where | Done when |
| --- | --- | --- | --- | --- |
| P14 | Input, output and context schemas | State is only `TypedDict`; a run cannot limit what it accepts or returns | `src/model.rs`, `src/settings_view.rs`, `src/nodegen.rs`, `tools/relay_run.py`, schema | A run returns only the output keys; a node and a tool read a context value; private keys stay internal. |
| P15 | Long-term memory (`BaseStore`) | Nothing is remembered across threads | same, plus `src/inspector.rs` | A value put in one run is read in another; exported module and runtime agree. |
| P16 | Multiple interrupts, editing state before resume | One `interrupt()` per node, no review or edit | `src/inspector.rs`, `src/nodegen.rs`, `src/runview.rs` | Two concurrent interrupts are resumed by id or order, in the app and the runtime. |
| P17 | Fork a saved run from an earlier step | Retry works only while the run's process lives | `src/history.rs`, `src/runview.rs`, `src/runpanes.rs` | A saved run is reopened, forked from an earlier step with edited state, and finishes. Saved checkpoints hold raw state, so the no-checkpoints-on-disk rule must be settled first. |
| P18 | Import `match` / dict-lookup / helper routers, f-strings, comprehensions | They become opaque rules or are skipped | `src/importer.rs` | Each pattern has a fixture and test, `check_langgraph.py` passes, untouched imports stay byte-identical. |
| P19 | `max_concurrency` setting | Parallel branches cannot be capped | `src/model.rs`, `src/settings_view.rs`, runners | — |
| P20 | Project templates (supervisor, RAG, reflection loop) | Common shapes are built by hand | New dialog, `fixtures/` or `workflows/` | — |
| P49 | Better auto-arrange and edge routing (`docs/AUTO_LAYOUT_DESIGN.md`) | Phases 1 to 3 are done, and of phase 4 the simple cards, tighter fit, the direction offer and folding of long chains (not those with a loop beside them), arranging only the selection and "back to X" tags (not for short returns, so a supervisor's workers keep their lines). Left: branch labels are still tiny when zoomed out; "asks" and handoff lines are not routed round cards | `src/layout.rs`, `src/canvas.rs`, new `src/route.rs` | On the sample graphs no line is behind a card and no unrelated lines lie on each other, checked by tests. |
| P23 | Edge waypoints (dragging an edge to re-route it) | Routes are automatic and can cross cards | `src/canvas.rs`, `src/model.rs`, project files | — |
| P56 | Evaluations: run a workflow against a file of test cases and score each answer | Runs can be compared only two at a time and by eye, so a prompt or model change cannot be checked over many inputs. LangSmith Studio and Langflow have this | `tools/relay_run.py` (new command), `src/runreport.rs`, `src/runpanes.rs`, `src/ci.rs`, project files | A case file in the project runs in the app and in CI, mock or live, with simple checks (equals, contains, a Python check); the result is a pass count that can be compared with an earlier one, and a failed case fails the CI job. |
| P57 | Downloads that install without building | The README asks for Rust and a source build, no release is published, and the macOS app is not notarised, so a downloaded copy is stopped by Gatekeeper. Needs P2, an Apple Developer ID, and preferably the rename (P45) first | `build_production.sh` (`package_app`), `docs/building.md`, `README.md`, release workflow | A notarised macOS app and a Linux archive can be downloaded from a release page and opened without Rust. Windows is offered only once it has been tested. |
| P58 | AI help to create or change a workflow from a description | Every block is placed and filled in by hand; LangSmith Studio and LangConfig draft agents from a description | New module, `src/projectdir.rs`, `schemas/`, `src/app.rs` | A description gives a proposed graph that passes validation and is shown as a change to accept or reject, with undo; model settings come from `LLM_*`; no secret value is sent. |
| P59 | VS Code integration | Relay is a separate window, while the LangGraph debuggers (GraphLoupe, VizLang) work beside the code | `src/inspector.rs`, `src/importer.rs` (source lines), `src/main.rs`; a small extension in its own folder | Decide the scope first. Smallest useful step: open a node's source at its line in the user's editor, and open the current `.py` in Relay from the editor. |
| P60 | Image and file input | Prompts are text only (`HumanMessage(prompt)`), and the chat has no attachments | `src/nodegen.rs`, `tools/relay_run.py`, `src/inspector.rs`, `src/runchat.rs`, `src/history.rs` | A file picked in the chat reaches a model that accepts it, in the app, the runtime and the exported module; saved runs keep a reference, not the content. |
| P61 | Document search (RAG) without writing it by hand | There is no ready-made retrieval tool; the RAG template of P20 would need one | `src/tooltpl/`, `src/tooltpl.rs`, `tools/relay_run.py` | A tool template searches a folder of documents, the embedding model comes from the environment, and an agent answers from it. |
| P62 | Decide: cost estimate of a run | Tokens are shown but no money, on purpose: prices change too often to keep right (`docs/agents/running.md`). LangConfig shows costs | `src/runlog.rs` (`kpis`), `src/env.rs`, `docs/reference/environment.md` | Decided. If yes, the user gives the prices through the environment, nothing is built in, and without them no cost is shown. |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons are
stand-ins. Windows builds are untested. See `docs/agents/gaps.md`.
