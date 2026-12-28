# Run tab: chat pane and final output

Status: phase 1 built. Added while building: the answer is drawn as Markdown (`src/markdown.rs`; links are not opened,
images not loaded, very long answers are cut on screen and *Copy* takes the source). Phases 2 and 3 are built.

As built, phase 2: `settings.chat_memory` names the key that receives the earlier requests and answers (`messages`: a
list of messages; a text key: `User: …` / `Assistant: …` blocks), `off`, or is absent (automatic: `messages` when the
request goes there, else off). Only runs that answered are sent; a retry's answer replaces the one it retried. *Clear*
forgets them. No cap beyond the transcript's 50 runs; agents trim with their own history limit.

Phase 3: while a run is going, the chat shows the reply being written by each node that leads to End (through routers
and merges only), or that writes the chosen output key.

## 1. Problem

* The Run tab starts a run from the whole state as JSON ("Input state (JSON)"). Most runs only need the request; the
  other keys keep their empty defaults.
* There is no "answer". The Result tab shows what each node returned, with the whole final state folded at the end.

## 2. Decisions

* The chat lives **in the Run tab's left pane**, not in a new tab or window, so the reply and the log show side by side.
* History and the run options start **collapsed**; the chat takes the room.
* The chat fills one key of the input JSON. `RunState::input` stays what a run starts with, so the runner protocol and
  `tools/graphelier_run.py` do not change.
* Each message is **a new run** with no memory of the earlier ones (phase 2 changes this, section 8).

Not chosen: a separate chat panel (a third column does not fit beside the log at 1440 px), and removing History in
favour of the Run viewer (ticking, deleting and comparing saved runs exist only in the History list).

## 3. Layout

```
| > History (12)                 |  Log  Timeline  Result  Compare                  |
| > Run options · Mock · 3 vars  |                                                  |
|                                |  > Preflight        8s                           |
|         Add a --version flag   |  > Developer     1m 40s                          |
| Preflight · Developer · Tester |  > Tester           51s                          |
| +- final_verdict · 4m 12s ---+ |  ...                                             |
| | Approved. 2 tests added.   | |                                                  |
| | Copy · Show log · State    | |                                                  |
| +----------------------------+ |                                                  |
| [ Describe what you want done ]|                                                  |
| Sends as: request v   {}  Send |                                                  |
```

Top to bottom in the left pane:

1. **History** header with the number of saved runs. Open, it shows today's `history_list`, with a capped height and its
   own scroll.
2. **Run options** header: everything else now in the pane (environment count, tracing, missing variables, Debugging,
   OpenAI API, Auto-stop, Python). Missing variables in a Live run stay visible as a red line while it is closed.
3. **Transcript**, scrolling, stuck to the bottom.
4. **Composer**, pinned at the bottom: text box, "Sends as:" menu, the state button and Send (Stop while a run is
   active).

The default split gets wider (about 420 px). The divider and its limits stay. The open / closed state of both headers is
kept between runs, as `input_open` is now.

## 4. Which key the request goes into

Candidates are state keys of type `str`, or `messages`, that no node writes (`Graph::node_writes`). In
`workflows/dev_pipeline.relay.json` that leaves exactly `request`.

The first rule that applies wins:

1. The workflow's saved choice (`settings.chat_input`), if the key still exists.
2. The only `str` candidate.
3. Among several, the first by the name order of `rundash::report::title_of_input` (`task`, `title`, `request`, ...).
4. `messages`, when there is no `str` candidate. The text is sent as `[{"role": "user", "content": text}]`. Agents
   with history write this key, so it is taken even though it is written.
5. Otherwise nothing is preselected and Send asks for a key.

`node_writes` returns nothing for imported nodes and for tool nodes, so it can offer a key that a node does write.
That is why the composer always shows the key ("Sends as: request") and lets the user pick any `str` key or
`messages`. A pick is saved in `settings.chat_input`.

**Full state.** The `{}` button swaps the composer for the current JSON editor, with "Reset to defaults" and the
"not valid JSON" hint. It edits the same `RunState::input`: the chat writes its one key into it and leaves the others
alone. While the JSON is invalid, Send is refused with the message `start_run` already gives. The canvas run controls
keep working and run the input as it stands.

## 5. Final output

A pure function (`runreport::final_output`) picks what to show from `results`, `final_json` and the graph. The first
rule that applies wins:

1. The saved choice (`settings.chat_output`): that key of the final state.
2. The last node result with a non-empty string value, ignoring `messages` and `on_error` keys. Dev pipeline:
   `final_verdict`, also on the rejected path, since it ends at the Finalizer.
3. The content of the last AI message in the final state's `messages` (text blocks only, when it is a list).
4. None: "Finished" with a link to the full state.

Details:

* A result with several string keys takes the node's `output_key`; without one, it shows each key with its name.
* Nodes that run in parallel and both lead straight to End each get a block, so one branch is not dropped by timing.
* The card names the key it shows, and has a menu to change `chat_output`.
* The same card is shown at the top of the Result tab.

## 6. Transcript

One entry per run: the request, a line of the nodes that ran, then the outcome.

| Run state | What the chat shows | Composer |
| --- | --- | --- |
| Running | the running node and its tool (`activity`) | Stop |
| Waiting for a person | the node's prompt as a bubble | answers it (`answer_run`); the reply is a bubble |
| Paused (step / breakpoint) | "Paused before X" | disabled hint; Step and Continue stay in the right pane |
| Finished | the final output card | new message |
| Failed | the first line of the error, "Show log" | new message |
| Stopped | "Stopped" | new message |

While the chat pane is shown, the amber reply box under the log goes away for human input, so there is one place to
type. It stays for pause / Step / Continue.

* A divider ("new run, no memory of the earlier one") separates entries.
* "Clear" empties the transcript. Saved runs are not touched.
* The transcript is per tab and lasts as long as the app; History is the record on disk.
* Retry from a node adds an entry marked "retried from X". It has no new request.
* Opening a saved run from History shows that run's request and outcome only; Close brings the session's transcript
  back. The request comes from the run's saved input and the chosen key; if that key is absent, the JSON is shown.

## 7. Implementation

| Where | Change |
| --- | --- |
| `src/runchat.rs` (new; add to the file map in `AGENTS.md`) | transcript and composer UI |
| `src/runlog.rs` | left pane: collapsed headers, call the chat; Result tab card; reply box condition |
| `src/runview.rs` | transcript entries on `RunState`, kept by `reset` and `keep_settings_of`; open state of the headers |
| `src/runreport.rs` | `final_output`, input key choice (pure, no egui) |
| `src/model.rs`, `projectdir.rs`, `project.rs` | `Settings::chat_input`, `chat_output` (absent = automatic) |
| `schemas/graphelier.workflow.schema.json` | the two settings (`additionalProperties` is false) |
| `README.md`, `docs/USER_FEATURES.md`, `docs/agents/running.md`, `ui.md` | describe it |

* **Runtime:** `graphelier_run.py` reads only the settings it knows, as with `layout`, so no `RUNTIME_VERSION` bump. Confirm
  with a test that `validate` accepts a project with both keys.
* **Secrets:** entries are built from scrubbed data (`results`, the saved input). A live request is passed through
  `RunState::scrub` before it becomes an entry, like any new source of text.
* **Imported graphs:** an untouched one must still export byte-identically; these settings never reach the code.
* **Old files:** both settings are optional.

### Tests

* `final_output`: each rule, the rejected path, two parallel end nodes, a `messages`-only graph, list content.
* Input key: each rule, including dev_pipeline giving `request`.
* The chat writes only its key; invalid JSON blocks Send.
* UI (`ui_tests.rs`): type and Send starts a run with the request; a human-input prompt is answered from the composer;
  History and Run options open on click.
* A secret typed into the composer does not appear in the transcript or the saved run.
* Existing `runlog::tests` that look for option labels on the Run tab need the header opened first.

## 8. Phases

1. Everything above.
2. Memory between messages. With `messages`, pass the earlier requests and answers in the next run's input. Without
   it, the workflow needs a key that receives the history; design that before building it.
3. The answering node's reply streams into the chat as it is written (`RunState::streaming`).

## 9. Open questions

* Should Enter send, with Shift+Enter for a new line? Proposed: yes.
* Should a workflow be able to hide the chat and open on the full state? Proposed: no, until someone needs it.
