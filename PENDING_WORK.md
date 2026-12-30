# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 30 December 2026.

`docs/agents/gaps.md` describes limits of the current behaviour.

## 2. Unverified paths

### P40. Appearance on Windows and Linux
* **Why:** Light / Dark / Auto was checked in the running app on macOS and works (29 December 2026). Windows and Linux were not tried.
* **What:** with *Auto* chosen, switch the system appearance while Graphelier runs, also after having forced Light or Dark;
  look at the window title bar, menus and tooltips.
* **Where:** `theme::apply` in `src/theme.rs`.

### P99. Screen reader and keyboard: not tried with a screen reader
* **Why:** controls now have names and a focus ring, checked by tests on `egui`'s accessibility tree. Nobody has used
  Graphelier with VoiceOver or a Windows screen reader, and nodes and lines cannot be moved or joined from the keyboard.
* **What:** walk the main screens with VoiceOver; decide how far the canvas should work from the keyboard.
* **Where:** `describe` and `focus_ring` in `src/app.rs`, `src/canvas.rs`.

## 3. Gaps in built features

P87 and P93 to P98 come from a review of the screens on 30 December 2026, on macOS. Windows and Linux were not tried.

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

### P82. Tints: a weak hover shade, and runs not looked at
* **Why:** white text on the hovered red button in dark Violet has a contrast of 4.38:1; the aim is 4.5:1. In dark Apricot the error
  red and the accent orange are close for people with red-green colour blindness.
* **What:** darken `danger_hover` in `DARK` and drop the exception in the test. Look at a failed run, in the Run tab and the Run
  viewer, in dark Apricot and dark Rose: every error should also show an icon or a word.
* **Where:** `src/theme.rs` (`DARK`, `every_tint_is_readable_in_light_and_dark`), `src/runlog.rs`, `src/rundash/view.rs`.

### P83. Fonts: wide ones in the narrowest inspector, Windows and Linux
* **Why:** with Verdana or Georgia some rows of the agent's form are wider than the narrowest inspector (270 points) and get cut off.
  The font list and the system font were only tried on macOS.
* **What:** let the widest rows wrap; choose a system, an interface and a code font on Windows and Linux.
* **Where:** `src/inspector.rs`; check with `GRAPHLR_TEST_UI_FONT=Verdana cargo test inspector_forms_fit`. `src/fonts.rs`.

### P84. How long the old names are still read
* **Why:** the app was called Relay before, and the old names are still read next to the new ones: `RELAY_…` variables,
  `relay.workflow.json` and the other old file names and formats, the `~/.relay` settings folder, `relay_tools`,
  the `.relay` history folder and the old tool-origin prefix. Each one costs code and tests on every change. Nothing has
  been released outside, so only internal workflows and tools use these names.
* **What:** decide the version that stops reading each old name, and whether to stop sooner (for example, the
  settings-folder move and the variables) than the rest. Until then the recommendation is to keep reading them until 1.0.
* **Where:** `src/brand.rs`, `src/convert.rs`, `src/config.rs` (`migrate_config_dir`), `src/tooltpl/prelude.py`,
  `tools/graphelier_run.py`, `docs/RENAME_PLAN.md` (section 7.2).
* **Done when:** the decision is written in this entry and in the user guide; the old names that are dropped are removed with
  their tests updated, and the rest are listed as still read.

### P87. Field borders are hard to see
* **Why:** (low) the borders of fields are 1.2 to 1.5:1 against their ground, so empty boxes nearly disappear. Faint text,
  the other half of this entry, is fixed. Disabled controls and the drag handle stay faint on purpose.
* **What:** decide whether the borders get darker; the colours of the dark Violet theme come from the Figma design.
* **Where:** `src/theme.rs`, `src/tints.rs`, `src/rundash/palette.rs`.

### P93. A long edge name is cut off in the inspector
* **Why:** (medium) the heading "from → to" of a selected edge is drawn without a width limit and runs off the window.
* **What:** shorten the names as on a node card, with the full text on hover.
* **Where:** `edge_inspector` in `src/inspector.rs`, `shorten` in `src/canvas.rs`.

### P94. The first screen gives no next step
* **Why:** (medium) a new user sees two unconnected nodes, "Nothing selected" and a red "2 issues"; the examples are in the
  *Open* menu only.
* **What:** on an untouched new workflow offer an example, a `.py` file to open and "drag an AI agent here"; show the issues
  after the first edit.
* **Where:** `src/canvas.rs`, `src/examples.rs`, `src/chrome.rs`.

### P95. Run tab: two filled buttons, and empty counters before a run
* **Why:** (medium) *Send* and *Run workflow* both start a run and both look like the main action; six counters showing 0 or –
  take the top of the tab before any run.
* **What:** one filled button on this tab; counters only once there is a run.
* **Where:** `src/runchat.rs`, `src/chrome.rs`, `src/runlog.rs`.

### P96. Inspector: helper text and long fields
* **Why:** (medium) beside the number fields it reads "0 = LLM_MAX_TOKENS (unset: no limit)", with 0 standing for unset.
  Python and prompt fields wrap badly at the usual width (dragging the panel wider is easy to miss).
* **What:** show "Default" for unset and keep the variable name in the hint; a button to open a code or prompt field larger.
* **Where:** `src/inspector.rs`, `src/ui_kit.rs`.

### P97. Small things from the screen review
* **Why:** (low) each is minor.
* **What:** many controls are 20 to 24 points (macOS: at least 20, usually 28); painted buttons have no pressed look (only menu
  rows do); most painted text is 11 to 12 points (macOS usual: 13); in *New workflow* Enter creates the folder but no button
  looks like the default, and "Without a folder" is unclear.
* **Where:** `button` in `src/app.rs`, `src/chrome.rs`, `src/canvas.rs`, the dialog in `src/folder.rs`.

### P98. The Run tab's log buttons overlap in a narrow window
* **Why:** (medium) at about 956 points wide (the smallest window with *Large* text) with a run loaded, *Export trace*
  is added to the row and *Expand all* is drawn over the *Result* tab. It was so before the header changed.
* **What:** wrap the buttons to a second row when they do not fit beside the tabs.
* **Where:** the log toolbar in `src/runlog.rs`.

### P101. MCP: parts without a test, and a rule it departs from
* **Why:** (low) nothing tests the URL rules one by one (`https` for remote servers, loopback `http`, ports, `#`) or the
  time limit of *List tools*; a trailing `#` got through the generated helper until a text comparison caught it. The 60 s
  default also departs from `AGENTS.md`: "Only tool output budgets may have a fallback".
* **What:** one URL table checked against the Rust, editor and runtime versions of the rule, and a listing that times out;
  then name the MCP limit as an exception in the rule, or drop the default.
* **Where:** `http_url_problem` in `src/mcp.rs`, `check_http_url` in `MCP_HELPER`, `mcp_http_url_problem` in
  `tools/graphelier_run.py`, `src/mcplist.rs`.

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
| P73 | Let coding agents (Claude Code, Codex) work on a workflow | Developers increasingly have an agent write the code; Flowise named this as its reason to close. Dify and Sim can be driven from such agents. An agent can already edit the project files and call `--validate-project` and the mock runner, but nothing tells it how, and its change is not shown on the canvas | A skill or guide file, perhaps a small MCP server; `schemas/`, `src/main.rs`, `src/merge.rs`, `src/folder.rs`, `src/canvas.rs` | Decide the form first (skill, MCP server or both). An agent changes a project, validates it and runs it with the mock model using only what we ship; Graphelier shows added, changed and removed blocks, to accept or reject. No secret value reaches the agent. Best done before P58, which needs the same review step. |
| P74 | Serve a workflow as an HTTP API, a web page or an MCP server | A project runs only from the command line (`run`, `validate`, `graph`) or through LangGraph Server, which is untested (P6). Langflow and Dify publish all of these; LangConfig exports FastAPI and Streamlit | `tools/graphelier_run.py` or a separate file, `src/ci.rs`, `src/folder.rs` (Export menu), `docs/guide/projects.md` | Finish P6 first, then decide which form is still needed. A project is started with one command, takes a request and returns the answer, listens only on this computer unless told otherwise, and needs no Graphelier. |
| P75 | Run workflow code and the shell tool in isolation | Both act with the user's own permissions; the shell tool has a policy, not a sandbox (`docs/guide/safety.md`). Dify and LangSmith offer sandboxes | `src/runner.rs`, `src/tooltpl/run_shell.py`, `BASH_CODE` in `src/model.rs`, `docs/guide/safety.md` | Decide the means first (a container, or what the system offers) and what happens on a computer without it. An opt-in run cannot read or write outside the folders it was given, shown by a test, and the safety page says what is and is not covered. |
| P76 | Deep Agents (`create_deep_agent`) | LangChain promotes it for long, multi-step work, and LangConfig supports it. There is no block for it. A file with only a deep agent does not open; one used as a node opens as an *AI agent* block (both tried 29 December 2026) | `src/importer.rs`, `src/model.rs`, `src/nodegen.rs`, `tools/graphelier_run.py`, schema | Decide first: import only, or a block of its own. At least, a file with only a deep agent opens with a clear message or picture, and one used as a node is named as such and exports unchanged, with a fixture and test. |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons are
stand-ins. See `docs/agents/gaps.md`.
