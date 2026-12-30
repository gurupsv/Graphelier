# Run viewer and observability

Read before changing the Run viewer, its sources or the Activity view. Paths are relative to the repository root. Start
at [AGENTS.md](../../AGENTS.md).

## Modules

### `src/rundash/`

the **Run viewer** tab (phase A of the observability plan): a singleton tab left of Settings (`App::rundash:
RunDashState { open, active, pick, .. }`, `open_rundash` / `close_rundash`, `overlay_active()` = Settings or Run viewer
in front, which switches the canvas shortcuts and panels off; `Ctrl/Cmd+Shift+R`, `Ctrl/Cmd+W` closes it first;
`switch_to` and `open_settings` clear `active`).

`report.rs` **`RunReport`** is the one neutral model the page draws (everything but id / title / status optional: a
source with less data still renders, panels say "not provided"); `from_run(&RunState, ..)` builds it from a live or
replayed run (passes = log groups, cache per pass from the model lines, per-call samples from `RunState::history`
(`CallPoint::cached`)), `title_of_input` finds the run's task in its input. `source.rs` **`RunSource`** (`id`, `name`,
`status` Ready / Needs(why), `caps` {range, workflow_filter}, `list(&Query)`, `load(id)`, `link`) is the interface every
source implements; `Worker` runs calls on a thread and answers over a channel (`Reply` carries a request number, stale
answers are dropped).

`local.rs` `LocalSource` = the saved runs of `<project>/.graphelier/runs` (replayed through `RunState::replay`); the run
going on now is not a source: the page builds it straight from the tab (`Pick::Live`, rebuilt when lines / groups /
status change or twice a second while it runs).

`palette.rs` **`Palette`** (dark = the Figma design, light = Graphelier's light colours): the page never uses `theme::pal()`;
it picks its palette from `theme::is_dark()`, so it follows Graphelier's Light / Dark / Auto setting (`ui.md`). `theme::tint()` picks the table: light uses the tint's
light colours; dark uses the Figma palette for Violet and the tint's dark surfaces and accent for the others. The agent colours
(`series`) are the same in every tint. `view.rs` draws the page with the painter from fixed section heights (`page_height`). Tests:
`app::smoke_tests::the_run_viewer_*`.

**Activity view** (`activity.rs` draws it, `steps.rs` builds `RunReport::steps` from the log lines, turns nested with
`runturn::nest`, plus `RunState::in_flight` for calls that have not ended): replaces the page body
(`ActivityState::open`; chip / row of *Recent activity*, `view::Action`), a virtualized list (fixed `ROW_H`; a step is
keyed by pass + place in it) and a detail pane (beside the list from 900 px, else below; long texts cut until *Show
all*). It draws from `RunReport` only, plus `activity::Live` for the live run (ticking times, streamed reply, Retry,
Answer in Run tab). A source without steps says so. **Follow** (live only, on until the user clicks, moves by key,
searches or scrolls up: `ActivityState::paused`), keys (`activity::keys`; `Esc` is handled in `mod.rs`), search (matches
cached per report in `ActivityState::found`, as texts are large) and **Export** (`activity::markdown`: every step
through the same `detail_of` as the screen; `App::export_activity` writes it with `safefs::write_atomic`). A provider
sends them as `run.steps` (`contract.rs` documents the shape; newest `MAX_STEPS` 5000 kept, `dropped` shown). Not built:
the design's agent filter (`docs/ACTIVITY_VIEWER_DESIGN.md`). Tests `app::smoke_tests::the_activity_view_*`.

**Langfuse (phase B, done)**: `langfuse.rs` `LangfuseSource` runs `tools/graphelier_obs_langfuse.py` (embedded with
`include_str!`, standard library only) as `python -I -c <script>` on the tab's interpreter (`App::run_python`);
`exec.rs` `call` speaks the **provider contract** (one JSON request on stdin, one JSON answer on stdout, a 45 s limit, 8
MB cap, no shell, answer parsed then scrubbed with `Scrubber::value`; keys and `LANGFUSE_BASE_URL` (`langfuse::script_env` fills it from `LANGFUSE_HOST` too) only through the
environment, which is just the `LANGFUSE_*` and proxy variables of the workflow / profile / shell); `contract.rs`
documents the contract and reads it into `RunEntry` / `RunReport` (every field optional, wrong types skipped, counts
capped). The viewer header has Source, a range (Last 24 hours default / week / month: `Range`, `Query::from_unix`) and
**All traces** (`Query::workflow`, default off). Traces of a workflow carry the tag `graphelier-workflow:<name>` (`relay-workflow:<name>` before the rename; each tag is asked for in a request of its own and the answers are merged):
`graphelier_run.langfuse_metadata` (runtime 29) sets `config["metadata"]["langfuse_tags"]`; Graphelier passes `GRAPHLR_WORKFLOW`
(`runview::run_env`) so imported graphs get it too. A trace is shown under the name in its tag, never the tab's
(`RunReport::workflow`, empty without a tag); its title comes from the input, else from the task keys of the output (a
retried run has no input). The script maps LangGraph spans to passes (children of the root
span), model calls to `calls` (cached tokens from `usageDetails`), `TOOL` observations to tool counts, and `steps_of`
makes the Activity steps (model and tool calls, events, innermost errors; inside a `TOOL` = a sub-agent, one level
deeper). It keeps at most 2000 steps and cuts the longest texts to fit a shared budget, as Graphelier reads at most 8 MB.
The header's *Profile* list (Langfuse source only, `RunDashState::langfuse_profile`, not saved) picks whose variables
are read; by default it follows the tab's profile and it never changes what a run gets.
A server in Langfuse v4 *events-only* mode answers 404 (naming `events_only`) to `/api/public/traces`; the script then
reads `/api/public/v2/observations`: root observations (`isRootObservation`) are the list, `traceId=` pages (cursor)
are one trace, input and output are JSON text to decode, and graph nodes are `CHAIN` observations.
While the source is read the header shows a spinner; a newly picked run replaces the old report with *Loading the run…*
(`fetching` in `rundash_ui`), a refresh of the same run keeps it on screen.
Page order (`view::page`): head, outcome + token + cache cards in thirds, four figures, the run flow (a lane per agent)
on two thirds with the context size (input tokens of each call in `RunReport::calls`) on the last third, timeline,
recent activity, footer. Both bar charts go through `call_bars`, which groups calls when there are more than fit: the
cache chart shows a group's average, the context chart its largest prompt.
Tests: fake HTTP server in `langfuse::tests`, `app::smoke_tests::the_run_viewer_reads_langfuse_from_the_profile_picked_there`, `app::smoke_tests::the_run_viewer_asks_langfuse_*`.

**Planned (phase C):** custom providers configured only in the per-user settings file (never from a workflow, which must
not make Graphelier run a program) speaking the same contract, a Settings "Observability" page, the contract documented in
`docs/`, a sample provider in `fixtures/`, a conformance test; the trace id in a saved run's `meta.json`
