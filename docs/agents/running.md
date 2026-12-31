# Running, the runtime and run history

Read before changing how a workflow runs, the run log, the runner protocol or history. Paths are relative to the
repository root. Start at [AGENTS.md](../../AGENTS.md).

## Running, debugging and verifying

```bash
cargo run --release -- fixtures/command_routing.py     # open a file at startup
cargo run -- --dump fixtures/react_agent.py            # print nodes/edges the importer found
cargo run -- --export fixtures/react_agent.py          # print the code Export would write (path on stderr)
cargo run -- --export fixtures/x.graphelier.json            # same for a project: file, folder or manifest
cargo run -- --export-project in.graphelier.json out_dir    # single file -> project folder
cargo run -- --validate-project dir                    # list what is wrong with a project folder
cargo run -- --check-tools [--library DIR]... PATH...  # linked tools out of date? (--update-tools updates them)
cargo test
cargo clippy --all-targets
python -m venv .venv && .venv/bin/pip install langgraph
.venv/bin/python tools/check_langgraph.py              # needs `cargo build` first
```

**Decision (21 Dec 2026, plan item 4.4): pause, step, breakpoints and retry are IDE-only debugging tools; the runtime
will not get them.** `graphelier_run.py` is for CI/CD and unattended runs, investigated through its log, `--events`,
`--output`, the step summary and Langfuse traces (`docs/guide/running.md`, "Graphelier or the runner"; the project README's
"Investigating a run" in `ci::readme`). Do not add a control protocol to it.
`tools/graphelier_run.py`'s `run` command (what CI runs) **ignores pause / step / breakpoints by design**: it calls
`build_app(d, ignore_breakpoints=True)` and warns on stderr when a node has pause before / after (nobody is there to
continue); only the generated `runner/graph.py` for LangGraph tooling (`ci.rs`) passes `ignore_breakpoints=False`.
Pause, step and retry exist only in `tools/graphelier_runner.py` + `runview.rs` (the in-app run); human input in the runtime
ends with exit code 3.
**Durable checkpoints** (`CHECKPOINT_URL`): `_checkpointer(needed)` (`nodegen::CHECKPOINTER_HELPER`, the same text in
`graphelier_run.py`, a `runtime` test compares them) returns an in-memory saver when the variable is unset and the graph
needs one (`needs_checkpointer`), none when it needs none, `InMemorySaver` for `memory`, `SqliteSaver` for `sqlite:PATH`
/ `*.db`, `PostgresSaver` (`setup()` on start) for `postgresql://`; a missing package is an `ImportError` naming it, any
other value a `ValueError` that names the scheme only (the URL may carry a password; the preset marks it secret).
Generated modules always compile with `checkpointer=_checkpointer(True|False)`; `graphelier_run.py run` takes `--thread-id`
(default: a new uuid per run when the store is durable, printed as `thread id: ..`; `"graphelier"` otherwise) and `--resume`
(`resume_command`: answers open questions through `--human`, or continues a run stopped between steps; refused without a
durable store, without `--thread-id`, for an unknown or finished thread); the exit-3 message gives the resume command.
**`tools/graphelier_runner.py` removes `CHECKPOINT_URL` before anything runs**, so Graphelier's own runs never write checkpoints
(see "Pause and retry"). Tests: `runner::tests::the_checkpointer_comes_from_checkpoint_url`,
`a_run_stopped_for_human_input_is_resumed_by_another_process` (set `GRAPHLR_TEST_POSTGRES_URL` to run it against a Postgres server too; its resume part needs `langgraph-checkpoint-sqlite` and
is skipped without it).

Tests against real services. The first two are skipped, and pass, when their variable is unset; the third is ignored unless asked for:
* `GRAPHLR_TEST_REDIS_URL=redis://127.0.0.1:6379/0`: the Redis cache; needs the `redis` package. CI sets it on Linux.
* `GRAPHLR_TEST_POSTGRES_URL`: see above.
* `GRAPHLR_TEST_LIVE_MODELS=provider:model,provider:model`: real model calls, **which cost money** (20 small workflows, each as a
  module and in the runtime, per model). The models must read images. Keys come from the shell (`ANTHROPIC_API_KEY`,
  `OPENAI_API_KEY`), never from a file here. Never run it in CI. A self-hosted server may fail the `named` and `serial` cases because it
  does not support those settings (LM Studio style servers do not). OpenAI's own service gets the picture cases through its
  Responses API, as its chat API refuses pictures from tools. The command, with the keys exported:
  `GRAPHLR_TEST_LIVE_MODELS=anthropic:claude-haiku-5-5,openai:gpt-4o-mini cargo test real_providers_accept -- --ignored`

`--dump` output is tab separated: `name`, `node <ident> <kind>`, `edge <from> <to> <static|join|dynamic|conditional>`
(routers are flattened to `source -> destination`), `warn <message>`.

Visual verification without a display (Linux): run under `Xvfb` with `LIBGL_ALWAYS_SOFTWARE=1`,
take a screenshot with ImageMagick `import -window root out.png`, and simulate input with
python-xlib's XTEST extension (`Xlib.ext.xtest.fake_input`; wheel = buttons 4/5). Screens are 1440x920.

Running: `runview::start_run` validates (`issues()`), writes what runs and spawns the runner. **A graph built in Graphelier
is run by the runtime**
(`tools/graphelier_run.py`, the file CI runs): `write_module` writes the workflow on screen (unsaved edits included) as a
project folder in
`<runtime_dir>/run/<slug>/` (`safefs::runtime_dir`, `projectdir::to_files`) plus `graphelier_app.py`, two lines that call
`graphelier_run.build_app(load_definition(..))`; the run log
has a "Runtime" line saying so (and when the folder's own `runner/graphelier_run.py` is another version). Imported graphs run
their own code (next to the source).
`GRAPHLR_RUN_MODE=codegen` in the environment Graphelier starts in brings back the generated module for built graphs (a way
out, and what `export::langgraph_python` still serves for
"Python module (.py)"). `tools/graphelier_runner.py` keeps only the GUI protocol (events, pause / step / retry, stdin) and
**imports the tracer, the offline model, the Responses API switch and Langfuse from
`graphelier_run.py`**, which `runner::script_path` writes next to it; `graphelier_run.emit` is replaced by the runner's `emit`.
There is one copy of those: change them in `graphelier_run.py` (and bump `RUNTIME_VERSION`).
The runner's module name for the runtime is the same in the process, so an in-app run always uses Graphelier's own copy of
the runtime, never the folder's. The runner protocol (events `start`, `update`,
`interrupt`, `breakpoint`, `checkpoint`, `paused`, `restart`, `done`, `error` and the detail events; replies as one line
on stdin) is documented at the top of
`tools/graphelier_runner.py`. `--mock`
replaces `init_chat_model` with an offline fake: an LLM router picks its
first route. Never run workflow code inside the editor process.

**Custom events (4.3d)**: the runner and `graphelier_run.py run` stream `custom` mode and call
`graphelier_run.custom_event(chunk)`,
which emits `{event: "custom", data}` with `node` when the publisher is known (`graphelier_run.track_publishers`, called
before the workflow is loaded or built, so that parallel nodes' lines are assigned). An approval's `interrupt` event
carries `calls: [{name, args}]`, which the Run tab answers with buttons (`App::answer_calls`). `get_stream_writer` is in the runtime's `exec_namespace` and an `IMPORTS` entry.
`apply_event` writes an `event · …` Info line, attributed to the single running node (`activity`), else to none; unlike
`llm_token` it is **saved** (it goes through `ingest`). Tests:
`runtime::tests::a_node_can_publish_custom_events_in_the_runtime_and_the_generated_module`,
`runner::tests::custom_events_of_a_node_reach_the_in_app_runner`,
`runview::tests::custom_events_show_under_the_running_node_and_replay_from_a_saved_run`.
**Streamed replies (4.3a)**:
* `graphelier_runner.py` adds LangGraph's `messages` stream mode, unless `GRAPHLR_STREAM_TOKENS=0`. That makes models stream;
  the
  loop ignores those chunks.
* The runner sets `GRAPHLR_STREAM_TOKENS=0` when a guardrail names personal data (see "Guardrails" in model.md).
* The tracer's `on_llm_new_token` batches pieces (12 characters or a newline) into `llm_token {node, text}` events.
* `RunState::streaming` holds each node's text so far: re-scrubbed as a whole after every piece, the last `STREAM_KEEP`
  characters kept. `llm_start` / `llm_end` / `llm_error` and `reset` clear it.
* `runlog::live_reply` draws it under a running group.
* `ingest` does **not** record `llm_token`: saved runs keep the `llm_end` answer only.
* The mock reports its model to tracers as `mock <model>` (`MockChat._identifying_params`); without a name Langfuse
  warns, and with the real one it would price mock calls.
* The mock streams its answer in 4-character pieces (`MockChat._stream`).
* `graphelier_run.py run` and generated modules never stream.
* Tests: `runner::tests::runs_the_authoring_demo_with_a_mock_model_and_human_reply` (pieces before `llm_end`, and none
  with
  the variable at 0) and `runview::tests::a_streamed_reply_shows_while_it_arrives_and_is_not_saved`.
Run details: `graphelier_runner.py` always attaches a small callback handler (`make_tracer`) that emits `node_start`,
`node_end`, `node_error`, `llm_start/end/error` and `tool_start/end/error` events (format at the top of the
script). Work is attributed to the **top-level** node it ran in (also for agents that run an inner graph).
`RunState::apply_event` (runview.rs) turns them into `NodeRun::Running/Failed`, `activity` (what a running node is
doing, shown as a pill under the node on the canvas), `node_stats` (time, calls, tokens) and log lines
(`LineKind::Node/Llm/Tool`, with `at` = seconds since start). The tracer adds `system` / `user` (all system and human
messages
before the first AI / tool message) to the **first** `llm_start` of a node execution (`Tracer.prompted`, reset by
`node_start`: later calls resend the same text);
`apply_event` turns them into one `LineKind::Prompt` line (`detail` = system, `body` = user) before that call's turn, so
it replays from saved runs and is scrubbed like everything else. The log is **grouped**: `RunState::groups` has one
`LogGroup` per node execution (a loop gives several) plus the "Run started" block; a `RunLine` points to its group
with `group`, the `Node` line is the header's position. Finished groups are folded by default, running / paused /
failed ones open, the user's click wins (`LogGroup::open`). Rendering rule learned the hard way: **a `Frame` inherits
the layout of the ui it is shown in**, so a frame inside `horizontal` lays its title, body and time out in one row;
`runlog::child_row` builds a vertical child ui of fixed width instead and paints tag and time at computed positions.
`runlog::tests` check this by reading the text positions of a rendered frame.
Inside a node execution the log shows **turns** (`runturn::build`): one row per model call plus the tool calls after it
(number, model time, tokens, tool, one-line input, outcome, time). A click opens the turn's lines (`child_row`); a turn
with a
failed call is open by default and never folds away; when a node ran more than `FOLD_ABOVE` turns all but the last
`KEEP_TURNS` fold into one "N earlier turns" row (`RunState::turns_all`, `turn_open` hold the user's choices; `fold_all`
resets them). `RunLine::call` (`CallInfo`) keeps duration, tokens and model / tool name as numbers: use it, never parse
titles.
**Text sizes in events:** the tracer clips prompts, replies, tool input and output by `graphelier_run._event_chars`:
`GRAPHLR_EVENT_CHARS` (0 = whole), unset = 600 (system / user prompts 20 000), so CI logs stay small. `runview::run_env`
sets 0 for Graphelier's runs unless the Environment sets it. Anything that draws a log text must cut it itself
(`runlog::block`, `activity::block`).
Everything from the runner goes through `RunState::ingest` (`scrub.rs`) before `apply_event`: **never log a secret**.
`start_run` builds the
`Scrubber` from `scrub::secret_values(global, local)`; a new event field that can carry text needs no change (all
strings and secret-named
fields are cleaned), a new *source* of text (a file, a new stream) must be passed through `RunState::scrub` too. It
narrows leaks to what Graphelier
shows and stores; Langfuse traces come straight from the Python process.
**Run history** (`history.rs`, `runview.rs`): `start_run` opens a `Recorder` in `<project dir>/.graphelier/runs`, or `.relay/runs` when only that exists (`brand::hidden_dir`) (project dir
the folder the project tools work in: saved project, else
imported source, else, for an unsaved workflow, `<settings folder>/runs`; under `cfg!(test)` the last case saves nothing
so tests never touch the
developer's settings folder). What is saved is what the UI was given **after the scrubber**: events (`ingest`), lines
added with `RunState::note` (program
output, "You replied"), the intro block (`RunState::intro`, `set_intro_summary`) and the actions that change state
(`resume`, `stop`, `process_exited`).
`RunState::replay` runs the same code over the file, so a saved run looks like the live one did (a file without an end
replays as failed, "Interrupted").
Rules: a line the run shows must either come from an event or go through `note` / `intro`, otherwise it is missing from
saved runs; a state change needs a
record kind (see the top of `history.rs`). `seal` writes `meta.json` when the run ends (also from `stop`); runs without
it list as interrupted. `Open` in the
left pane's History replaces `App::run` with the replay (`keep_settings_of` carries the settings over, `viewing` marks
it, `clear_view` ends it) and is refused
while a run is active. Compare keeps a `Summary` of the chosen run (`RunState::baseline`). The Timeline reads `groups`
and the calls' `at` / `call.ms`;
the failed / waiting band is `runpanes::outcome_band` (a run the user stopped is not shown as a failure). The trace file
(`trace_json`) has structure only,
never prompts or tool output. Tests: `runview::tests` (replay, secrets), `runreport::tests`, `history::tests`,
`app::smoke_tests::a_run_is_saved_next_to_the_project_listed_opened_and_compared`.
Run tab figures: `RunState::tok` (`Tokens`: input, of which cached, output, of which reasoning; `llm_end` carries
`cached_tokens` /
`reasoning_tokens` when the provider reports them), `history` (`CallPoint`), `model_ms` / `tool_ms`; `runlog::kpis`
turns them into the tile strip
(no prices: they change too often to keep right). `RunState::note_call` counts repeated tool calls per node, within
the latest 8 calls (`CallSig::repeats`: the same tool and input up to spacing, whatever came back; or an input that also
differs in numbers and temporary file names **and** the same result up to those, so that reading other lines of a file
is no repeat): a hint at `LOOP_ALERT_AT` (4), and at `loop_stop` (Settings > Run, saved
as `Config::loop_stop`) `stop_why` makes `poll` end the run. `runlog::alert` also reports a model call waiting far
longer than the average (`stalled_model_call`) and a node whose **prompt cache stopped matching**
(`RunState::cache_collapse`: its latest 3 calls each read 20k+ tokens with under 20% cached after an earlier call of it
was at least half cached; `NodeStats::recent_cache`).
Cache and size figures: `llm_end` carries `cached_tokens` also when 0 and `cleared` (old tool results context editing
replaced in what was sent, counted by the tracer from the placeholder); a model line's title shows "N% cached" and "N
old tool results cleared";
`tool_end` carries `chars` (size of the whole result) and `truncated`, shown as "12.3k chars, start shown"; `meta.json`
has `tokens_cached`; the Input tokens tile shows the cached share. `RunState::rail` lists the workflow's nodes with
their state; `node_filter` limits the
log to one of them. **Responses API option** (Run tab -> Run options, `RunState::responses_api`, remembered in the tab's
profile, as Mock / Live is): `start_run` adds `GRAPHLR_OPENAI_RESPONSES=1`
to the spawn environment only (it is not one of the user's variables and stays out of the log's variable list);
`graphelier_runner.py`
`install_responses_api` then wraps `init_chat_model` so OpenAI / Azure OpenAI models get `use_responses_api=True` unless
the code sets it.
Live runs only; models built another way (`ChatOpenAI(...)` directly) are not touched, and generated code stays free of
it.
**Pause and retry** (`graphelier_runner.py`, `runview.rs`): the runner streams LangGraph's `checkpoints` mode (a checkpointer
is injected with `app.checkpointer = InMemorySaver()` when the graph has none; `GRAPHLR_CHECKPOINTS=0` or a LangGraph
without that mode turns it off, and the `start` event says `controls`). Stdin lines starting with U+001E are JSON
control commands (`pause`, `resume{step}`, `retry{checkpoint, step, env}`); every other line is a reply (`Handle::reply`
strips U+001E). A `Control` thread reads stdin so `pause` works while a node runs; the main thread holds *between*
steps: at each new checkpoint with a `next` it emits `checkpoint` and, when held, `paused{next, state}` and waits for
`resume`. `--step` starts held, `--serve` keeps the process alive after `done` / `error` and waits for `retry` (the app
always passes `--serve`; the Rust tests that use `Handle::spawn` do not, so the process exits). A retry re-imports the
module (`load_module`), gives the new graph the old checkpointer, emits `restart{state}` and streams `None` from the
checkpoint's config (a fork; `get_state` and every stream after a reply use the thread's newest checkpoint, not the forked
one, or the reply would be lost). Rust side:
a `paused` event sets `RunState::paused` with status `Waiting` (so the band, reply box and status are the breakpoint
ones), `pause_now` / `go_on` send the commands and write notes (`note` + `resume`, so saved runs replay them),
`LogGroup::checkpoint` is the checkpoint announced for the node before its `node_start`, `RunState::retry_ok` (refreshed
by `poll`) says the process is alive and the run ended without Stop. `App::retry_from` writes the module again, builds a
*new* `RunState` (settings, scrubber rebuilt, the handle moved over), starts a new `Recorder` and sends `retry`;
`write_module`, `run_env` and `open_recorder` are shared with `start_run`. A retry shows only what ran from the
checkpoint on; the earlier steps are in the run it continued (History / Compare). Never persist checkpoints to disk:
they hold raw state that the scrubber has not seen. `Handle::spawn_with` takes extra runner flags; `script_path` writes
the script atomically because tests and tabs start runners in parallel. Tests: `runner::tests` (real Python: pause,
step, retry), `runview::tests`, `runlog::tests`,
`app::smoke_tests::a_real_run_pauses_before_each_step_and_a_node_can_be_retried_afterwards`.
Tokens are always shown through `runlog::tokens` (`65.3k`, `1.7M`). The Node library and the inspector are drawn on the
Graph tab only; on the
Run tab the status bar shows no canvas figures and no run status, on State & tools it shows neither Grid / Snap nor run
status. A run's state is the dot on the Run tab (`runlog::tab_dot`, tooltip `status_line`) and the Total run time tile;
the tab row adds words only for "Needs your reply". A stopped run is `RunStatus::Failed` with `stopped` set: read it
through `state_word`, so it does not show as a failure. The Run panel draws no headline of its
own: it starts with the `kpis` tiles, which are drawn only once there is a run
(`status != Idle`), then the bands. A waiting or paused run's prompt is in `runpanes::outcome_band`.
`tool_start` / `tool_end` / `tool_error` carry the LangChain run `id`; `RunState::pending`
queues each start under it (first-in-first-out per node and tool when an older runner sends none), so parallel calls to
one tool keep their own input. All detail events are optional: an older runner or
a missing field changes nothing. Every event carries `t` (seconds on the runner's clock, set in `emit`):
`RunState::event_time` uses it, so log
lines and node durations show when the work happened, not when a frame read the pipe (a hidden window or a sleeping Mac
used to show 0 s nodes). Add new event kinds there, with a test feeding JSON lines to `apply_event`.

Tracing: `graphelier_runner.py` adds `langfuse.langchain.CallbackHandler` to the run `config["callbacks"]` when both
`LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` are in the environment (`GRAPHLR_LANGFUSE=0` disables it), and calls
`get_client().flush()` after the last event (the process is short-lived). It degrades to a stderr message if the
package is missing, never to a failed run. `langfuse_callbacks` first asks `server_problem` (a TCP connect, 3 s, skipped
behind a proxy): when nothing accepts the connection it says so and the run is not traced. `warn_unreachable_models`
does the same check in the background for `MODEL_URLS` (`OPENAI_BASE_URL` ...) of a run with real models and only prints a
note. Both runners use them; exported modules do not. The key rule lives in `env::tracing` (UI status line in State & tools
-> Observability and the Run tab): keep the two in step. The tests use a fake `langfuse` package on PYTHONPATH.
Generated/exported code is deliberately free of Langfuse code.

LangSmith: `turn_off_langsmith` in `graphelier_runner.py` sets the `*_TRACING` variables to false and calls
`langsmith.configure(enabled=False)` before the workflow is loaded, because LangChain would send everything unscrubbed.
Only the in-app runner does: the standalone runtime and exported modules trace as LangChain does.

## Modules

### `src/runtime.rs`

the standalone runtime that ships in every project folder: embeds `tools/graphelier_run.py` (`GRAPHELIER_RUN_PY`),
`runner_files(g)` (runner/graphelier_run.py +
runner/requirements.txt: `tools/requirements.txt`, then the providers of the models in use that the default list does not already name, subgraphs and fallback models included). The runtime
is data-driven: it reads `graphelier.workflow.json` and builds the LangGraph at start-up (exit codes 0 ok / 1 failed / 2 bad
definition / 3 human input needed / 4 timeout; `run`, `validate`, `graph`). Its node semantics are a Python port of
`nodegen.rs` / `export.rs` / the state inference of `model.rs`: **change one, change the other**,
`tools/check_authoring.py` (section 4, runtime parity) fails when they drift. Bump `RUNTIME_VERSION` in the file
together with `projectdir::RUNTIME` for every change (a test compares them); definitions record the oldest runtime they
need

### `src/runner.rs`

spawns tools/graphelier_runner.py (embedded with include_str!), JSON-lines events, stdin replies. The input is the first
line of stdin (`--input -`), never an argument: other users can read a command line. No line may be lost: a
missing `done` leaves the run on Running, as `--serve` keeps the process. So the runner moves file descriptor 1 to stderr
before any user code runs, `Scrubber.obj` turns values `json.rs` cannot read into text (NaN, more than 60 levels), and
`forward` replaces bytes that are not UTF-8. `Handle::stop` sends `stop`: the runner ends every program below it
(`end_everything`; the shell tool gives a command its own session, which killing Python would leave at work), then itself,
and is killed after `STOP_TIME` if it does not. With `--serve` the closing of its stdin does the same, for an app that is gone

### `src/runview.rs`

RunState, start/stop/answer/poll, event handling (`apply_event`), log groups, per-node run status for canvas badges
(`node_run`, plus `node_count` / `node_preview` for the badge tooltip)

### `src/runlog.rs`

the "Run" tab UI: figures strip, input pane (the Mock | Live switch and Run / Stop live in `chrome::run_controls`),
draggable split, grouped log (node headers, one-line turn rows, code blocks, filters, search), Result view. Painted
headers/tags/times; egui layout only for text blocks. `status_line` / `tab_dot` are for the Run tab button
**Result tab:** `RunState::results` (one `NodeResult` per return of a node) is shown node by node (latest open, earlier
runs folded) with the whole final state folded at the end **Folding:** prompt and result lines (`LineKind::Prompt` /
`Update`) fold under their title (`fold_title`, `RunState::line_open`, folded by default; Collapse all folds them,
Expand all opens them; a search keeps them open)

### `src/runturn.rs`

pure log logic, no egui: turns (a model call plus the tool calls after it), folding of earlier turns (`plan`), one-line
tool input, `[exit code N]` outcome

### `src/runreport.rs`

pure functions of `RunState`: `timeline` (lanes, bars with the wait for a person from `LogGroup::waits_from`, call marks), `summary` / `compare_totals` / `compare_nodes` /
`compare_state`, `trace_json`. The wait is taken out of node time (`Bar::waited` → `NodeSum::seconds`, `NodeSum::waited`) and
out of a pass's duration in `rundash/report.rs` (`Pass::secs`, `Pass::waited`), so a slow reply does not read as slow work. The run's
total (`Summary::seconds`, `RunReport::seconds`) keeps the wait: it is the time the run took, and the Duration row says so.

### `src/runpanes.rs`

Run tab panes of phase 3: `timeline_view`, `compare_view`, `App::history_list` (tick boxes, Select all, two-step Delete:
`App::hist_sel` / `hist_confirm`, UI only; `delete_past` never touches `RunState::recording_id`), `outcome_band` /
`outcome_row`, `open_past`, `compare_past`, `export_trace`

### `src/runchat.rs`, `src/markdown.rs`

The left pane: History and Run options (folded, one open at a time, `RunState::history_open` / `options_open`), the
transcript and the composer. It takes `CHAT_SHARE` of the tab until its divider is dragged (`RunState::split`).
*Focus chat* (`chat_focus`) hides the figures and the right pane; a paused run clears it, and so does whatever opens a
view of the right pane. The chat only writes one key into `RunState::input` (`runreport::input_key` / `with_request`), so the runner
and `graphelier_run.py` know nothing of it. In the transcript only what was sent is in a box (`bubble`: yours against the right edge, a question of the run on the
left); answers are plain text (`answer_card`, the boxed form, is for the Result view). The answer is `runreport::final_output` over the node results, cached in
`answer_cache`; `Settings::chat_input` / `chat_output` override both choices, set in the *Chat settings* menu
(`chat_settings`) together with `chat_memory`. A finished run becomes a `ChatTurn`
(`archive_turn`, built from scrubbed data only) before `RunState` is replaced: `start_run`, `retry_from`, `open_past`.
Memory between messages is the chat's too: `runreport::memory_key` /
`exchanges` / `with_history`, kept as `RunState::sent_memory` and laid over the input by `refresh_input`. The live reply
is `ChatTurn::live`, from `RunState::streaming` (scrubbed). The transcript sticks to its end, but each run is scrolled
to once (`RunState::chat_followed`) and a finished answer is jumped to from its start once (`answer_shown`), or from the top of its run when what stands
above the answer takes a third of the transcript or less; *Continue* and *Undo clear* reset both (`scroll_chat_again`), since they put turns above the one on screen. A saved run on screen is shown alone, until *Continue* (`continue_saved`) makes
it this session's run and rebuilds the transcript from its input (`runreport::history_of`, the reverse of
`with_history`); `RunState::continued` then keeps *Run again* away, which would run the app's input, not that one. The requests as typed are kept in memory only (`RunState::sent`, `typed`, `recall`) for *Send again* and
the arrow keys (`sent` stands in for the transcript's text only while its scrubbed form is what is shown); the transcript and the history file hold the scrubbed text. `markdown.rs` is a dependency-free reader and painter: links are never opened,
images never loaded.

### `src/history.rs`

run history on disk: `Recorder` (one `run.jsonl` per run in `<project>/.graphelier/runs/run-<unix>/`, a `meta.json` once it
ended, a `.gitignore` with `*` in the hidden folder), `list`, `delete` (by id, only `run-…` folders that `list` shows), `Meta`,
`Outcome`, the record builders, UTC date / age text. Keeps `KEEP_RUNS` (30) runs; past 64 MB a file keeps every record
with its texts cut to 600 characters (hard stop at 78 MB). `list` also reads each run's starting input (`Past::input`: the head's, or the `start` event's when
personal data is removed). `App::refresh_past` turns it into the request shown in a History row (`Past::asked`) and
drops the input, and reads the runs again when the chat's request key changes.

### `src/scrub.rs`

`Scrubber`: removes secrets (exact values of secret variables, key shapes, `password=` assignments, JSON fields with
secret-like names, PEM private keys) from every runner event and stderr line before the UI stores it
