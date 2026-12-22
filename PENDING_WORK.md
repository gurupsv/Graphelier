# Pending work

**The single list of open work.** Anything found but not done goes here after review (checked that it is real and still
open), with why, what and where. Remove an entry when it is done. Last reviewed: 22 December 2026.

`IMPROVEMENTS_21DEC.md` keeps the longer scope and acceptance criteria of the items it numbers (given below in
brackets). `docs/agents/gaps.md` describes limits of the current behaviour.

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
* **Why:** `CHECKPOINT_URL=postgresql://…` is documented but has never run. (3.1)
* **What:** run the resume test with `RELAY_TEST_POSTGRES_URL` set. Needs a Postgres server and two packages.
* **Where:** resume test in `src/runner.rs`; `_checkpointer` in `src/nodegen.rs` and `tools/relay_run.py`.

### P6. LangGraph Server: `dev` and `build`
* **Why:** neither has been run. A built image may leave out `relay.workflow.json`, which is outside the one dependency
  folder (`./runner`), so the server would fail to load the graph. (5.2)
* **What:** install `langgraph-cli`, run both, fix the generated `langgraph.json`. Then decide on auth, store and
  durable checkpointer settings.
* **Where:** `src/ci.rs`, `runner/graph.py` as written by it.

## 3. Gaps in what was just built

### P7. Guardrails do not cover everything (2.2e)
* **Why:** personal data can still reach logs, traces or a model.
* **What:** workflow state, run logs and traces keep the original text; LLM routers, tool-call arguments and structured
  answer fields are not checked. Check whether the live streamed reply in the Run log shows text before redaction. No
  way to add your own middleware.
* **Where:** `GUARDRAILS_HELPER` in `src/nodegen.rs` and its copy in `tools/relay_run.py`; `src/runview.rs`, `src/scrub.rs`.

### P8. Two agents trimming history side by side lose messages
* **Why:** trimming replaces the whole list, so only the later agent's messages survive. Today it is only documented.
* **What:** remove only the old messages by id, or make validation report parallel agents that both trim. Trimming by
  token count is not offered.
* **Where:** `TRIM_HISTORY_HELPER` in `src/nodegen.rs`, `tools/relay_run.py`, `parallel_write` checks in `src/model.rs`.

### P9. Drawn agent loop is thinner than AI agent (2.4)
* **Why:** choosing it means losing options, and building one is manual.
* **What:** an "Expand agent" action; summarising, fallback models, call limits and "ask first" for the loop; tools that
  read the state; a tool call in mock runs so the loop can be tried offline.
* **Where:** `Kind::Model` / `Kind::ToolNode` in `src/model.rs`, `src/nodegen.rs`, `src/inspector.rs`,
  `tools/relay_run.py` (`model_node`, `install_mock_llm`).

## 4. Documentation

### P10. Stale statements about what is built
* **Why:** they list finished work as still to do.
* **What:** `docs/LANGGRAPH_CAPABILITIES.md` section 3 and `docs/agents/gaps.md` still name guardrails and PII
  redaction as next. Re-check that the capabilities doc mentions project folders, pause / retry, history, profiles and
  the tool library. (0.1)
* **Where:** those two files.

### P11. README module list is incomplete (0.2)
* **Why:** eight files are never mentioned.
* **What:** add `env.rs`, `history.rs`, `runlog.rs`, `runpanes.rs`, `runreport.rs`, `runturn.rs`, `scrub.rs`,
  `toolsync.rs`, or replace the list with a link to the file map in `AGENTS.md`.
* **Where:** `README.md`, "Layout".

### P12. README "What works" table is behind (0.3)
* **Why:** readers miss features.
* **What:** pause / step / retry, history / timeline / compare, profiles, tool library and package mode, Responses API.
* **Where:** `README.md`, "What works".

### P13. Check documents against behaviour
* **Why:** user documentation will be generated from `docs/USER_FEATURES.md`.
* **What:** its Part 2 was condensed from the README without trying the features again; `docs/agents/` was only spot
  checked. Verify one area at a time and add what was verified.
* **Where:** `docs/USER_FEATURES.md`, `docs/agents/`.

## 5. Feature backlog

Larger items, not started unless said. Scope and acceptance criteria: `IMPROVEMENTS_21DEC.md`.

| Id | What | Why | Where |
| --- | --- | --- | --- |
| P14 (3.2) | Input, output and context schemas | State is only `TypedDict`; a run cannot limit what it accepts or returns | `src/model.rs`, `src/settings_view.rs`, `src/nodegen.rs`, `tools/relay_run.py`, schema |
| P15 (3.3) | Long-term memory (`BaseStore`) | Nothing is remembered across threads | same, plus `src/inspector.rs` |
| P16 (3.4) | Multiple interrupts, editing state before resume | One `interrupt()` per node, no review or edit | `src/inspector.rs`, `src/nodegen.rs`, `src/runview.rs` |
| P17 (3.5) | Fork a saved run from an earlier step | Retry works only while the run's process lives | `src/history.rs`, `src/runview.rs`, `src/runpanes.rs` |
| P18 (4.5) | Import `match` / dict-lookup / helper routers, f-strings, comprehensions | They become opaque rules or are skipped | `src/importer.rs` |
| P19 | `max_concurrency` setting | Parallel branches cannot be capped | `src/model.rs`, `src/settings_view.rs`, runners |
| P20 | Project templates (supervisor, RAG, reflection loop) | Common shapes are built by hand | New dialog, `fixtures/` or `workflows/` |
| P21 (6.2) | Auto-layout button, left-to-right orientation | Layout runs only on import; the orientation control does nothing | `src/layout.rs`, `src/canvas.rs` |
| P22 (6.3) | Reorder tabs by dragging | Convenience | `src/docs.rs`, `src/chrome.rs` |
| P23 (6.4) | Copy / paste / duplicate, multi-select, find node, edge waypoints | Everyday editing is slow without them | `src/canvas.rs`, `src/app.rs` |
| P24 (6.5) | Wider UI and layout tests | Tests only show that screens draw | `src/app.rs` smoke tests |

## Accepted limits (not pending)

Recorded so they are not raised again as new work: Quit in the Dock and logging out do not ask about unsaved tabs; no
macOS app menu or Cmd+H; export drops comments between wiring statements and turns constants into strings; icons and
fonts are stand-ins. Windows builds are untested. See `docs/agents/gaps.md`.
