# Running and debugging

How to run a workflow in Graphelier, follow what it does and find out what went wrong. To run one outside Graphelier, see
[Projects, export and CI](projects.md).

- [Starting a run](#starting-a-run)
- [Chat and final answer](#chat-and-final-answer)
- [Following a run](#following-a-run)
- [Pause, step and retry](#pause-step-and-retry)
- [Run viewer and activity](#run-viewer-and-activity)
- [History, timeline and compare](#history-timeline-and-compare)
- [Tracing](#tracing)
- [When a CI run goes wrong](#when-a-ci-run-goes-wrong)

## Starting a run

Press **Run workflow** (`Ctrl/Cmd+Enter`). The button becomes **Stop** while a run is going. Runs use a Python on your
computer with LangGraph installed: [First steps](first-steps.md#3-set-up-the-virtual-environment) sets it up, and
[Settings](settings.md#python) explains which Python is chosen.

**Mock or Live.** The switch sits beside the run button.

- **Mock** (the default) uses an offline fake model. It needs no API key.
- **Live** calls real models with your API keys. Graphelier remembers your choice.

A run in Graphelier uses the workflow on screen, unsaved edits included, and the same runner code that CI uses. Set
`GRAPHLR_RUN_MODE=codegen` before starting Graphelier to run the generated Python module instead (see the
[environment reference](../reference/environment.md#graphelier-and-its-runner)).

*Use Responses API* (Run options, Live only) makes OpenAI and Azure OpenAI models created with `init_chat_model` use
OpenAI's Responses API. Code that builds `ChatOpenAI(...)` itself is unchanged.

If the log says `OPENAI_BASE_URL: http://… can't be reached`, nothing answered at that address when the run started. Stop the
run and check the network or the address: calls to such a server can wait for minutes before they fail.

## Chat and final answer

The left side of the Run tab is a chat. Type what you want done and press *Send* (Enter; Shift+Enter for a new line). Beside the button, *Real models* or
*Mock model* says what sending calls. While a run is going, what you type stays in the box. Your
messages sit on the right; the answers, and the questions of a workflow, on the left. The answer appears as formatted Markdown, with `python` code blocks in colour. While it is written the chat follows the newest text; when the run
finishes, or you open a saved run, the chat shows the answer from its start (also after *Continue* and *Undo clear*), with your message above it
when that is short. Links show their address and are not opened; images are not loaded. A very long
answer is shown up to a point, with *Show all* below it. *Copy*, under the answer, gives the whole source text. *Run workflow*, above, starts a run too, but with the input state as it stands, not with what is
typed in the box.

*History* (earlier runs) and *Run options* sit above the chat, one open at a time. Drag the grip between the chat and
the log to resize them. *Focus chat* gives the chat the whole tab, without the log and the figures; *Show log*, *Full
state* or pressing it again brings them back. A paused run brings them back too and ends *Focus chat*.

*Chat settings*, under the box, holds three choices, saved with the workflow:

| Choice | What it means | Automatic choice |
| --- | --- | --- |
| *My message goes into* | The state key your text fills. | A text key no node writes, else `messages`. |
| *Send earlier answers with it* | Whether, and in which key, earlier requests and answers go along. | Yes only when the message goes into `messages`. |
| *Show as the answer* | The state key shown as the *Answer*. | The last text a node wrote, else the last AI message. |

The button reads *Set up chat* when no key can take a message yet; the menu then says to add one on the *State &
tools* tab. *{ } State* shows the whole input as JSON.

**Reuse a request.** *Edit request*, under your message, puts its text back in the box; *Send again*, under the last
answer, starts it once more. In the empty box, the Up arrow brings back what you sent earlier and Down goes forward again. A
failed run shows the first line of its error, with *Show details* for the rest and *Copy error*.

Each message is a new run. `messages` is read by agents that keep conversation history and by Model blocks. A text key is
read only by a prompt that names it, such as `{state.history}`. *Clear* forgets what was said; *Undo clear* brings it back until
the next run.

Questions from a Human input block, and tool approvals, are answered in the same box.

## Following a run

**On the canvas.** The running node pulses, and a label under it says what it is doing. Finished nodes get a green dot
(hover for time, calls, tokens and output), failed nodes a red one, paused nodes an amber one.

**The dot on the Run tab** shows the state from anywhere:

| Dot | Meaning |
| --- | --- |
| Pulsing yellow | Running |
| Amber ring | Waiting or paused |
| Green / red / grey | Finished / failed / stopped |

**The figures strip**, shown once there is a run, holds model and tool calls, total time with the model's share, input tokens (with the cached part),
output tokens (with the reasoning part) and how fast the prompt grows.

**The log** has one row per node run. Open a row for its prompts, model calls, tool calls and result.

- Running and failed nodes are open and finished ones folded. *Expand all* and *Collapse all* change that.
- Filter by node, or by All, Nodes, Model, Tools or Errors; search the text; *Follow* stays at the newest line; *Copy log*
  copies it.
- The **Result** tab holds the final state.

**Repeats and slow calls.** A band warns when a node keeps making the same tool call, or when a model call takes far
longer than usual. *Auto-stop on repeats* (Settings > Run) can end the run after 5, 8, 12 or 20 repeats.

**Live text.** A model's reply appears while it is written.

- It is cleaned of secrets like the rest of the log and is not saved in history; the finished answer is.
- Streaming happens only in Graphelier's own runs.
- To turn it off, set `GRAPHLR_STREAM_TOKENS=0` before starting Graphelier (see the
  [environment reference](../reference/environment.md#graphelier-and-its-runner)). Do this for an OpenAI-compatible server
  on a custom base URL: LangChain does not ask such servers for token usage while streaming, so token figures would read 0.

**Progress from your own code.** A Python step or tool can publish progress:

```python
write = get_stream_writer()
write({"page": 1, "of": 20})
```

It shows as an `event · …` line under the running node and is saved with the run. LangGraph does not say which node wrote
it, so with parallel nodes the line stays outside every node.

**Secrets.** Everything a run prints passes a scrubber first. Values of secret variables, common key formats, `password=…`
and private keys are replaced by `••••••`.

## Pause, step and retry

- **Pause** holds the workflow before its next step; a node that is running finishes first. **Step** runs one step and
  holds again, and **Continue** goes on.
- **Pause after each step** (Run options) holds the next run before its first step.
- **Retry from here:** after a run has finished or failed (not stopped), hover a node in the log, or use the button in the
  red band. Graphelier reads the workflow again, so your edits count, and continues from the state saved just before that node.
  A retry is a run of its own in the history.

**Limits of retry.** It needs the run's Python process, which stays alive until you start another run, open a saved run or
close the tab. It must use the same Mock or Live mode. All steps' states are kept in memory meanwhile.
`GRAPHLR_CHECKPOINTS=0` turns Pause and Retry off (see the
[environment reference](../reference/environment.md#graphelier-and-its-runner)).

## Run viewer and activity

The chart button at the right of the tab row (`Ctrl/Cmd+Shift+R`) opens an overview of one run, current or saved. *Open
activity* shows every step: passes, model calls, tool calls, waits and errors, with everything recorded about each.

Beside the run flow, *Context size* shows the input tokens of each model call, oldest first, with the largest as *Peak*.
Bars that keep rising mean an agent's prompt grows with every call.

The keys for moving around the viewer are listed in [Keyboard shortcuts](../reference/keyboard-shortcuts.md#run-viewer).

A live run is followed until you pick a step or scroll up; *Follow* or *Jump to latest* turns it back on. *Export* saves
the whole run as Markdown, prompts and tool output included, with secrets masked.

**Langfuse as the source.** Steps can come from a Langfuse trace instead. Very long texts are cut there. *Profile* in the
header chooses whose address and keys are read. Langfuse v4 servers in events-only mode are supported.

## History, timeline and compare

The last 30 runs are saved, after the scrubber, in a hidden `.graphelier/runs` folder next to the project (a project with runs saved under
an older name keeps using its old folder; see [Upgrading from the earlier name](upgrading.md#what-keeps-working)). The folder ignores
itself in git. Each run in *History* shows the first line of what was asked.

- **Open** shows a saved run as if it had just run. *Continue*, in the banner above and under the answer, carries on that conversation: the
  earlier messages are rebuilt from the run and your next one is sent with them (when *Send earlier answers with it* is
  on). It replaces the transcript on screen. A continued run has no *Run again*, because it ran with its own input: use *Send
  again* in the chat.
- **Compare** measures the run on screen against it: totals, per node and final state. A node's time leaves out the time it
  waited for your reply, so a slow answer does not read as a slower node; the total time still counts the wait.
- **Delete** removes ticked runs from the disk for good.
- **Timeline** draws one lane per node with its executions, calls and errors. Time spent waiting for you has its own colour. Click a
  bar to open it in the log.
- **Export trace** saves the structure of a run, without prompts or tool output, as one JSON file to share.

Graphelier records prompts, replies and tool results whole, so run files can get large. Past 64 MB a file keeps every step with
its texts cut to 600 characters.

## Tracing

**Langfuse.** Set `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY` and `LANGFUSE_BASE_URL` (or the older `LANGFUSE_HOST`), and
have the `langfuse` package in the Python of the run. For Graphelier's environment, set the keys first, then press
**Install packages and use it** on **Settings > Python**. In your own environment, run `pip install langfuse` with it
active. The Run viewer needs the address for Langfuse Cloud too. Nodes, model calls and tool calls are then traced.
`GRAPHLR_LANGFUSE=0` turns it off (see the [environment reference](../reference/environment.md#storage-and-tracing)).

- A project folder's runner traces too.
- If nothing answers at the Langfuse address when a run starts, the log says so and that run isn't traced.
- An exported `.py` module gets the handler only when the workflow declares `LANGFUSE_PUBLIC_KEY` in Environment, and
  attaches it when run as a script. Code that imports `app` passes its own callbacks.

**LangSmith** is off in runs started in Graphelier, and the run says so when your variables asked for it: LangChain would
send every prompt and tool argument there without removing secret values or personal data. The project's own runner and
exported code trace when `LANGSMITH_TRACING=true` and `LANGSMITH_API_KEY` are set, unscrubbed.

## When a CI run goes wrong

The difference between the app and the runner is explained in [How Graphelier and the runner fit together](how-it-works.md).
To debug a run that failed in CI:

1. Read the job log: one line per node, model call and tool call, secrets hidden.
2. Keep `--events events.jsonl` as a build artifact for the full event stream.
3. Turn on Langfuse tracing in the job to see every prompt, answer and tool call.
4. Open the same project folder in Graphelier with the same input, and pause, step or retry there.
