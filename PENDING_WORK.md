# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 22 December 2026.

`docs/agents/gaps.md` describes limits of the current behaviour.

## 1. Do first: protect and check what exists

### P2. Add a git remote and push
* **Why:** the repository has no remote, so the branch (37 commits ahead of `main`) has no backup.
* **What:** `git remote add origin <url>`, then `git push -u origin validation-hardening`. Needs the repository URL.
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
  most N messages*. Run a drawn loop with a real model and tool (mock runs never ask for a tool, and no real provider
  call has been made by any test).
* **Where:** `src/inspector.rs` (`model_form`, `tool_node_form`, `guardrails`), `src/library.rs`, `src/canvas.rs`.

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

### P41. Some symbols draw as empty boxes
* **Why:** the bundled fonts lack them: seen on *Refresh* and *Overview* in the Run viewer, and on the *Result* view
  button and node filter chips of the Run tab.
* **What:** draw them with `src/icons.rs` or use characters the fonts have.
* **Where:** `src/rundash/mod.rs`, `src/rundash/activity.rs`, `src/runlog.rs`, `src/runpanes.rs`.

### P7. Guardrails do not cover everything
* **Why:** personal data can still reach logs, traces or a model.
* **What:** workflow state, run logs and traces keep the original text; LLM routers, tool-call arguments and structured
  answer fields are not checked. Check whether the live streamed reply in the Run log shows text before redaction. No
  way to add your own middleware.
* **Where:** `GUARDRAILS_HELPER` in `src/nodegen.rs` and its copy in `tools/relay_run.py`; `src/runview.rs`, `src/scrub.rs`.

### P8. Two agents trimming history side by side lose messages
* **Why:** trimming replaces the whole list, so only the later agent's messages survive. Today it is only documented.
* **What:** remove only the old messages by id, or make validation report parallel agents that both trim. Also add trimming by
  token count: only a message count is offered.
* **Where:** `TRIM_HISTORY_HELPER` in `src/nodegen.rs`, `tools/relay_run.py`, `parallel_write` checks in `src/model.rs`.

### P9. Drawn agent loop is thinner than AI agent
* **Why:** choosing it means losing options, and building one is manual.
* **What:** an "Expand agent" action that converts an existing AI agent into the loop; summarising, fallback models, call limits and "ask first" for the loop; tools that
  read the state; a tool call in mock runs so the loop can be tried offline.
* **Where:** `Kind::Model` / `Kind::ToolNode` in `src/model.rs`, `src/nodegen.rs`, `src/inspector.rs`,
  `tools/relay_run.py` (`model_node`, `install_mock_llm`).

### P26. Parallel writes by Tool nodes are not checked
* **Why:** two parallel Tool nodes writing the same key pass validation and fail only at run time.
* **What:** work out the keys a Tool node returns where its code allows, or warn when parallel branches include Tool nodes.
* **Where:** `node_writes` / `parallel_write_issues` in `src/model.rs`; same rule in `tools/relay_run.py`.

### P27. Subgraph usability
* **Why:** a subgraph is hard to inspect.
* **What:** show the child's own steps in the run log, open it by double-click (today the inspector button), support a single-file `.relay.json` child.
* **Where:** `tools/relay_runner.py`, `src/runlog.rs`, `src/canvas.rs`, `subgraph_of` in `src/nodegen.rs`.

### P28. Structured answers are flat only
* **Why:** replies with nested data cannot be typed.
* **What:** nested objects, enums, optional fields.
* **Where:** `ANSWER_TYPES` in `src/model.rs`, `src/inspector.rs`, `src/nodegen.rs`, `tools/relay_run.py`, schema.

### P29. Tool approval is basic
* **Why:** the reply is typed, and MCP tools cannot be gated.
* **What:** approve / reject buttons, separate answers for several calls in one turn, "ask first" for MCP tools.
* **Where:** `src/runlog.rs`, `src/inspector.rs`, `_tool_approval` in `src/nodegen.rs` and `tools/relay_run.py`.

### P30. MCP support covers tools only
* **Why:** servers needing sign-in or keeping state do not work well.
* **What:** resources, prompts, sampling, OAuth, one session per run, listing a server's tools in the UI (names are typed).
* **Where:** `src/mcp.rs`, `src/settings_view.rs`, MCP helpers in `src/nodegen.rs` and `tools/relay_run.py`.

### P31. Tool features
* **Why:** tools take simple arguments and return text.
* **What:** nested or Pydantic argument schemas, content blocks / artifacts, writing state from a tool.
* **Where:** `src/toolparams.rs`, `src/model.rs`, `src/nodegen.rs`, `tools/relay_run.py`.

### P32. Model options not offered
* **Why:** tool use cannot be forced or serialised, and provider settings cannot be passed.
* **What:** `tool_choice`, `parallel_tool_calls`, provider-specific arguments, following the environment rule.
* **Where:** `_llm_options` in `src/nodegen.rs` and `tools/relay_run.py`, `src/inspector.rs`.

### P33. The model router picks one route
* **Why:** it cannot fan out.
* **What:** choosing several routes at once, and a `Send` result from the model.
* **Where:** `_ask_route` in `src/nodegen.rs` and `tools/relay_run.py`.

### P34. `Send` and `Command` authoring limits
* **Why:** some graphs cannot be drawn or are not shown clearly.
* **What:** mark map branches and handoffs on the canvas, a map payload other than the state plus the item, editable hand-written `Send` / `Command` code, `Command` from Tool nodes.
* **Where:** `src/canvas.rs`, `src/importer.rs`, `src/nodegen.rs`, `tools/relay_run.py`.

### P35. Functional API is import-only
* **Why:** such workflows are a read-only picture.
* **What:** authoring and writing back, branches and loops of the entrypoint, tasks calling tasks, more `await` forms.
* **Where:** `src/importer.rs`, `src/export.rs`.

### P36. Node cache limits
* **Why:** cached results are lost between runs, and imported modules get no cache.
* **What:** a durable cache; `compile(cache=..)` for nodes added to an imported graph.
* **Where:** `src/export.rs` (`uses_cache`), `tools/relay_run.py`.

### P37. No OpenTelemetry
* **Why:** only Langfuse (and LangSmith through its own variables) can receive traces.
* **What:** an opt-in, environment-driven OpenTelemetry hook.
* **Where:** `env::tracing`, `tools/relay_runner.py`, `tools/relay_run.py`, `src/export.rs`.

### P38. Tool-call limit never tested by a run
* **Why:** the model-call limit is run end to end, the tool limit is not; mock runs call at most one tool.
* **What:** let the mock call a tool more than once and test `LLM_MAX_TOOL_CALLS` and the node value.
* **Where:** `install_mock_llm` and `_call_limits` in `tools/relay_run.py`, tests in `src/runner.rs`.

### P39. Custom events of parallel nodes are unassigned
* **Why:** with several nodes running, a published line sits outside any node.
* **What:** find the publishing node, for example from LangGraph's subgraph or task metadata.
* **Where:** `custom_event` in `tools/relay_run.py`, the `custom` case in `src/runview.rs`.

### P43. Agent tools: what the scan fixes did not try
* **Why:** the Windows branches (folder lock, `taskkill`) have never run. An MCP server still gets a new session per
  call, which for stdio starts the process again.
* **What:** run `check.py`'s tools on Windows; consider a session that stays open.
* **Where:** `src/tooltpl/lock.py`, `run_shell.py`, `BASH_CODE` in `src/model.rs`, `_mcp_tools`.

### P44. Run chat: memory and a streaming answer
* **Why:** each message is a new run with no memory, and the answer appears only when the run ends.
* **What:** phases 2 and 3 of `docs/RUN_CHAT_DESIGN.md`. A workflow without `messages` needs a key that receives the
  history; design that first.
* **Where:** `src/runchat.rs`, `src/runreport.rs`, `src/runview.rs`.

## 4. Documentation

### P13. Check documents against behaviour
* **Why:** user documentation will be generated from `docs/USER_FEATURES.md`.
* **What:** its Part 2 was condensed from the README without trying the features again; `docs/agents/` was only spot
  checked. Verify one area at a time and add what was verified.
* **Where:** `docs/USER_FEATURES.md`, `docs/agents/`.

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
| P23 | Edge waypoints (dragging an edge to re-route it) | Routes are automatic and can cross cards | `src/canvas.rs`, `src/model.rs`, project files | — |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons and
fonts are stand-ins. Windows builds are untested. See `docs/agents/gaps.md`.
