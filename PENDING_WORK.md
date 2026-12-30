# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 29 December 2026.

`docs/agents/gaps.md` describes limits of the current behaviour.

## 1. Do first: protect and check what exists

### P69. The restart after a real update
* **Why:** updating 0.1.1 to 0.1.2 with the button works (29 December 2026). The automatic restart that was added afterwards was tried
  only with a stand-in for the installer. It runs in the version you update *from*, so the first real one is the update after the
  release that contains it.
* **What:** at that update, check that Graphelier restarts by itself with the same workflows open.
* **Where:** `src/update.rs`.

### P4. Try the new features in the running app
* **Why:** they are tested headlessly only; layout and wording have not been seen.
* **What:** Model and Tool node blocks, their inspector panels and library cards; the Guardrails section; *keeping at
  most N messages*; the arrows and dots that used to draw as empty boxes (tested against the fonts, not seen); *Expand
  into a loop* and the loop's own options; the Approve / Reject buttons of the chat; dragging, hiding and showing the
  library and inspector. In the Run viewer: the timeline's *Output tokens* and *Cache hit* headings, the run flow's curves and
  arrows (needs a run with several passes), and, with the Langfuse source, the page layout, the *Profile* list, the loading
  spinner and the trace link. The newer settings: a Tool node that picks the way, *What each run receives*, the router's
  several-branches and task fields, tool writes / artifact / classes, the MCP checkboxes and **List tools**, *Choose
  file…* and double-click for subgraphs, step lines in the run log, and the dashed goto / handoff lines.
* **Where:** `src/inspector.rs` (`model_form`, `tool_node_form`, `guardrails`), `src/library.rs`, `src/canvas.rs`, `src/rundash/`.

### P45. Search India's own trademark register for "Graphelier"
* **Why:** the US, EU, WIPO and other registers in TMview have no such mark (29 December 2026, `docs/RENAME_PLAN.md`). India's
  copy there ends on 4 May 2026 and looks incomplete, so India is not settled. Another rename gets harder with every release.
* **What:** search `graphelier`, `graphel` and `grafel` in classes 9 and 42 (a person has to: it needs a code sent by email or
  phone, and a captcha). Ask a trademark lawyer before registering the name, selling, or marketing in France ("Graphélie").
* **Where:** https://tmrsearch.ipindia.gov.in/tmrpublicsearch/; outside the code.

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

### P40. Appearance on Windows and Linux
* **Why:** Light / Dark / Auto was checked in the running app on macOS and works (29 December 2026). Windows and Linux were not tried.
* **What:** with *Auto* chosen, switch the system appearance while Graphelier runs, also after having forced Light or Dark;
  look at the window title bar, menus and tooltips.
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

### P46. Run the live provider test against Anthropic and OpenAI
* **Why:** the test (tool choice, parallel tool calls, provider arguments, a tool that returns a picture, routers with several
  branches and with tasks) has run only against one self-hosted OpenAI-compatible server (30 December 2026): 32 of 40 cases passed.
  The other 8 are settings that server does not support: a tool chosen by name, and parallel calls off. That says nothing
  about the providers' own services, least of all Anthropic's, which takes other requests.
* **What:** run it for one Anthropic and one OpenAI model (command in `docs/agents/running.md`, "Tests against real services").
  Fix what a provider refuses, or give a clear message.
* **Where:** `real_providers_accept_what_graphelier_sends` in `src/runner.rs`.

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

### P77. The capability list was written for older LangGraph and LangChain versions
* **Why:** `docs/LANGGRAPH_CAPABILITIES.md` was read from `langgraph` 1.2.24 and `langchain` 1.5.2. The tests on GitHub already pass with
  1.3.6 and 1.7.1 (29 December 2026), but nobody has looked at what those versions add or deprecate.
* **What:** go through the release notes since then, update the list, and add what is worth building here. Update the
  "Tested with" line in `tools/requirements.txt`.
* **Where:** `docs/LANGGRAPH_CAPABILITIES.md`, `tools/requirements.txt`.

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
| P57 | Downloads that open without a warning | A tag builds macOS (Apple silicon, with a `.pkg` installer) and Windows; v0.1.2 is the latest release. The README does not mention the downloads and asks for Rust and a source build. The macOS app and its installer are not notarised and the Windows program is not signed, so all get a warning on opening. Needs an Apple Developer ID. Other platforms: P72 | `release.yml`, `build_production.sh` (`package_app`), `docs/building.md`, `README.md` | A notarised macOS app can be downloaded from the release page and opened without Rust or a warning, and the README says how. |
| P72 | Builds for Intel Macs, Linux and Windows | **Decided 29 December 2026: later, once most features are built and validated.** Releases have no Intel Mac or Linux file. The Windows x64 zip is published, but nobody has started the program (P43), it has no installer, and it is built as a console program. The in-app update installs only on macOS | `release.yml` (matrix), `build_production.sh` (has the targets `macos-universal`, `macos-x64`, `linux-*`, `windows-*`), `src/update.rs` (`installers`, `can_install`), `docs/guide/install.md` | A release has files for Intel Macs, Linux and Windows, and each has been started on a real computer of its kind. An Intel Mac updates itself (the updater already accepts `macos-universal.pkg` and `macos-x64.pkg`). Decided for Linux and Windows: an update in the app, or the release page as now. |
| P58 | AI help to create or change a workflow from a description | Every block is placed and filled in by hand; LangSmith Studio and LangConfig draft agents from a description | New module, `src/projectdir.rs`, `schemas/`, `src/app.rs` | A description gives a proposed graph that passes validation and is shown as a change to accept or reject, with undo; model settings come from `LLM_*`; no secret value is sent. |
| P59 | VS Code integration | Graphelier is a separate window, while the LangGraph debuggers (GraphLoupe, VizLang) work beside the code | `src/inspector.rs`, `src/importer.rs` (source lines), `src/main.rs`; a small extension in its own folder | Decide the scope first. Smallest useful step: open a node's source at its line in the user's editor, and open the current `.py` in Graphelier from the editor. |
| P60 | Image and file input | Prompts are text only (`HumanMessage(prompt)`), and the chat has no attachments | `src/nodegen.rs`, `tools/graphelier_run.py`, `src/inspector.rs`, `src/runchat.rs`, `src/history.rs` | A file picked in the chat reaches a model that accepts it, in the app, the runtime and the exported module; saved runs keep a reference, not the content. |
| P61 | Document search (RAG) without writing it by hand | There is no ready-made retrieval tool; the RAG template of P20 would need one | `src/tooltpl/`, `src/tooltpl.rs`, `tools/graphelier_run.py` | A tool template searches a folder of documents, the embedding model comes from the environment, and an agent answers from it. |
| P62 | Decide: cost estimate of a run | Tokens are shown but no money, on purpose: prices change too often to keep right (`docs/agents/running.md`). LangConfig shows costs | `src/runlog.rs` (`kpis`), `src/env.rs`, `docs/reference/environment.md` | Decided. If yes, the user gives the prices through the environment, nothing is built in, and without them no cost is shown. |
| P63 | Workflow title under the canvas buttons | With Large text, or in a small window, a long workflow title runs under *Align to grid* (seen with WeatherHelper at Large). `ui_tests::no_screen_paints_text_over_text` leaves the canvas out, so it does not notice | `src/canvas.rs`, `src/ui_tests.rs` | The title is shortened before the buttons, and the layout test covers it. |
| P73 | Let coding agents (Claude Code, Codex) work on a workflow | Developers increasingly have an agent write the code; Flowise named this as its reason to close. Dify and Sim can be driven from such agents. An agent can already edit the project files and call `--validate-project` and the mock runner, but nothing tells it how, and its change is not shown on the canvas | A skill or guide file, perhaps a small MCP server; `schemas/`, `src/main.rs`, `src/merge.rs`, `src/folder.rs`, `src/canvas.rs` | Decide the form first (skill, MCP server or both). An agent changes a project, validates it and runs it with the mock model using only what we ship; Graphelier shows added, changed and removed blocks, to accept or reject. No secret value reaches the agent. Best done before P58, which needs the same review step. |
| P74 | Serve a workflow as an HTTP API, a web page or an MCP server | A project runs only from the command line (`run`, `validate`, `graph`) or through LangGraph Server, which is untested (P6). Langflow and Dify publish all of these; LangConfig exports FastAPI and Streamlit | `tools/graphelier_run.py` or a separate file, `src/ci.rs`, `src/folder.rs` (Export menu), `docs/guide/projects.md` | Finish P6 first, then decide which form is still needed. A project is started with one command, takes a request and returns the answer, listens only on this computer unless told otherwise, and needs no Graphelier. |
| P75 | Run workflow code and the shell tool in isolation | Both act with the user's own permissions; the shell tool has a policy, not a sandbox (`docs/guide/safety.md`). Dify and LangSmith offer sandboxes | `src/runner.rs`, `src/tooltpl/run_shell.py`, `BASH_CODE` in `src/model.rs`, `docs/guide/safety.md` | Decide the means first (a container, or what the system offers) and what happens on a computer without it. An opt-in run cannot read or write outside the folders it was given, shown by a test, and the safety page says what is and is not covered. |
| P76 | Deep Agents (`create_deep_agent`) | LangChain promotes it for long, multi-step work, and LangConfig supports it. There is no block for it. A file with only a deep agent does not open; one used as a node opens as an *AI agent* block (both tried 29 December 2026) | `src/importer.rs`, `src/model.rs`, `src/nodegen.rs`, `tools/graphelier_run.py`, schema | Decide first: import only, or a block of its own. At least, a file with only a deep agent opens with a clear message or picture, and one used as a node is named as such and exports unchanged, with a fixture and test. |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons are
stand-ins. See `docs/agents/gaps.md`.
