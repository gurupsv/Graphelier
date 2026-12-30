# Run viewer: the full activity view

Status: all four steps of section 9 are built (`src/rundash/activity.rs`, `steps.rs`, `contract.rs`,
`tools/graphelier_obs_langfuse.py`; runtime 36). The agent filter drawn in section 2 is not built. Export is a Markdown file of the whole run.
Where the code differs from the text below: a step carries `figures` and `blocks` as lists of named texts in place of
the fixed fields of section 7, running calls come from `RunState::in_flight`, list and detail sit side by side from
900 px, and a run file past 64 MB has a hard stop at 78 MB.

The "Recent activity" card of the Run viewer (`src/rundash/view.rs`, `activity`) shows one line per finished pass and a
chip "N entries in the log". This design turns that chip into the door to a full view of the run: every step, how long it
took, how it ended, and everything known about any one step.

## 1. Entry and exit

* The chip becomes a button, **Open activity (N entries)**.
* A row of "Recent activity" is clickable and opens the view with that pass selected.
* The view replaces the page body inside the Run viewer tab (not a modal, not a new tab). The source and run pickers in
  the header stay. **Overview** button or `Esc` goes back, to the same scroll position.

## 2. Layout

```
[<- Overview]  Activity  (Failed)  6m 12s · 4 passes · 9 model · 14 tools · 182k tokens · 81% cached   [Follow]
[All] [Model] [Tools] [Errors]   agent: All v   search...                          [Expand all] [Export]
+--------------------------------------------+--------------------------------------------------+
| > Preflight  ok         3 steps     41s    | run_shell  cargo test                            |
| > Developer  ok         5 steps   3m 05s   | Tester · tool · +3:55                            |
| v Tester     failed     4 steps   2m 26s   | Took 2m 04s   exit 101   14.2k chars             |
|     +3:48  model  Run the test suite  7s   |                                                  |
|       +3:55  tool  cargo test      2m 04s  | Input     ...                         [copy]     |
|     +6:01  model  One test fails      8s   | Output    ...                         [copy]     |
|     +6:09  error  Recursion limit          | Requested by model call at +3:48                 |
|   Failed after 6m 12s at Tester            |                                                  |
+--------------------------------------------+--------------------------------------------------+
```

Below 1000 px the detail pane goes away and the selected step's detail opens under its row.

## 3. The list (minimal by default)

Three levels, nothing else:

1. **Pass** (one execution of a node): name, "run 2" for loops, state, step count, duration. Tokens show on hover.
2. **Model call**: time, one line (start of the reply, else "calls read_file, grep"), duration.
3. **Tool call**, indented under the model call that asked for it: tool name and one-line input
   (`runturn::one_line_input`), duration. A sub-agent's steps indent one more level under its `ask_*` call.

Also as rows: waiting for input, breakpoint, custom event, program output, error. The last row is always the outcome
("Finished in 12m 4s", "Failed after 6m 12s at Tester", "Stopped"), and selecting it shows the final state.

Default folding: finished passes closed; running, waiting and failed passes open. A run with one pass opens it.
Colour is used only for failures, waiting and the running spinner. A thin bar under each duration shows its share of
the pass, so the slow step stands out without reading numbers.

## 4. The detail pane (as much as is known)

Every detail has a title line (what, where, offset and wall-clock time), a figure grid, then sections. Each text block
has copy, wrap and "show all". A field the source does not have is left out, never shown as zero.

| Selected | Figures | Sections |
| --- | --- | --- |
| Pass | duration, model time vs tool time, model and tool calls, input / cached / output tokens, iteration | why it ran (previous pass), state update it returned, prompts given, failed steps, **Retry from here** |
| Model call | duration (and the node's average), input, cached %, output, thinking, model, old tool results cleared | reply, tools it asked for (each a link), system and user prompts, last message sent |
| Tool call | duration, exit code, result size, truncated or not, repeat count | input as key / value, output, the model call that asked for it, sub-agent steps |
| Waiting | how long it waited | the question, your reply; **Answer in Run tab** |
| Error | when, after how long | message, traceback, **Retry from here** |
| Outcome | total duration, totals | final state (readable, with Copy JSON) |

Prompts are recorded for the first model call of a pass only. Later calls say "same prompts as step 1" and link to it.

## 5. Live runs

* The running step has a spinner and a ticking timer. Its detail shows the streamed reply (`RunState::streaming`) or the
  tool's input.
* **Follow** (on by default) keeps the newest step selected and in view. Scrolling up or clicking a step turns it off; a
  "Jump to latest (5 new)" pill turns it on again.
* The existing alerts (possible loop, stalled model call, cache stopped matching) show as one band under the summary.

## 6. Keyboard

`Up` / `Down` move, `Right` / `Left` open and close, `E` next error, `/` search, `Esc` back.

## 7. Data

The view draws from the neutral model, not from `RunState`, so every source can fill it. `RunReport` gets
`steps: Vec<Step>`:

```
Step { id, pass, parent, kind: Model | Tool | Waiting | Error | Event | Output,
       title, start, secs, state, tokens, exit, size, repeat, model,
       blocks: Vec<(label, text)> }
```

* **Local and live:** built in `report::from_run` from `lines` and `groups`, using `runturn::nest` and `runturn::build`
  (the same grouping as the Run tab, so the two never disagree).
* **A running tool call** has no log line until it ends. It comes from `RunState::activity` and the pending input, so
  `RunState` needs to expose those.
* **Start times** of finished calls are `at - ms`, because a line is stamped when the call ends.
* **Langfuse / custom providers:** an optional `steps` array in the provider contract, capped like the other lists.
  Without it the view lists the `activity` entries and says step details are not provided.
* The list draws only visible rows: fixed row height, so long runs stay fast.

## 8. The limit on "as much as possible"

The tracer (`tools/graphelier_run.py`) clips the model reply, the last message, tool input and tool output to **600
characters**, and the result line is cut at 6,000. System and user prompts keep 20,000. So today a detail pane can only
show the start of most texts, and saved runs do not hold the rest.

**Decided:** Graphelier records full texts; large run files are fine, since runs that are not needed can be deleted in the
Run tab's History.

* The clip becomes `GRAPHLR_EVENT_CHARS`. Graphelier sets it to 0 (no clip) for its own runs. Unset, it stays 600, so CI logs do
  not change. The 6,000 cut on the result line goes too.
* The text still goes through the `Scrubber` before it is shown or saved.
* A run file still has a 64 MB cap, and today recording **stops** there, which would lose the end of the run. Instead,
  past the cap the recorder keeps writing every event with its texts cut to 600, so steps and the outcome are never lost.
* The log in memory drops its oldest lines past 3,000. The view must say when that happened and not show the run as
  complete.
* Graphelier still keeps only the newest 30 runs per project and removes older ones itself.
* The Run tab draws the same lines, so it shows long blocks cut with "show all" to stay fast.

Not recorded at all today, and so not in the view: the full message list sent to the model, and why a router chose a
branch (only the next pass shows it).

## 9. Order of work

1. `Step` in `RunReport` and the list with the detail pane, for local and live runs.
2. The higher clip limit (runtime change: bump `RUNTIME_VERSION`, run `check_authoring.py`).
3. Follow mode, keyboard, search, export.
4. `steps` in the provider contract and the Langfuse script.
