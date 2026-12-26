# Relay · Agentic Workflow IDE (Rust)

A native desktop implementation of the Figma design **Relay · Agentic Workflow IDE**,
built with [`eframe`/`egui`](https://github.com/emilk/egui) 0.38.

```
cargo run --release
```

The window opens at the design size (1440 × 920). Every region is placed at the exact
coordinates, sizes, colours and radii read from the Figma frame (node `2:2`).

## Building a workflow from scratch

Several workflows can be open at once: each has its own **tab** above the canvas (graph, selection, zoom,
unsaved state and run are per tab; a run keeps going while you work in another tab). `Ctrl/Cmd+N` or **+**
opens the New dialog (a name and a folder; **Without a folder** gives an untitled tab), **Open** puts a file or project folder in a new tab (or replaces an untouched one, and switches to the tab if
the file is already open), `Ctrl/Cmd+W` or **×** closes a tab (asks to save when it has changes), and
`Ctrl+Tab` / `Ctrl+Shift+Tab` cycle through them.

1. **New** gives an empty canvas with Start and End.
2. Drag blocks from the library: **AI agent**, **Model** and **Tool node** (an agent loop drawn out), **Tool** (a Python step), **Update state**,
   **Human input**, **Conditional** (a decision), **Merge**, **End**.
3. Drag from a block's output port to another block's input to set the flow. Click an edge to choose
   *as soon as the source finishes* or *after all joined sources finish* (parallel branches).
   Lines go round the blocks in their way, also after you move one.
   Zoomed out below 60%, blocks show just their icon and a readable name.
   **Auto-layout** also suggests the other direction of flow when the graph would fit clearly larger that way. It folds straight runs of more than 8 blocks into columns.
   With two or more blocks selected it becomes **Arrange selection**, which moves only those.
   A line returning four or more steps back shows as a **back to X** tag; point at it to see the line.
   Point at a block, or select it, to trace its lines: they are highlighted and the others fade.
   The library and the inspector beside the canvas can be widened or narrowed by dragging their edge (double-click:
   usual width) and hidden with the button in their corner; a button brings each back, and Relay remembers both.
4. Select a block to configure it in the inspector:
   * **AI agent** – model (`provider:model`), system prompt, user message with `{state.key}`
     placeholders, temperature, tools, conversation history, the state key that receives the answer.
   * **Shared instructions** (State & tools) – a file in the project folder, such as `AGENTS.md`, and/or typed text that
     is added after the system prompt of every AI agent and Model node; each node can switch it off. The file can also come from
     `LLM_SHARED_PROMPT_FILE`. It is read when the workflow runs, relative to `RELAY_PROJECT_DIR` (from Environment or
     the shell; else, in Relay, the workflow's folder, and outside it the current folder), and a missing file stops the run.
   * **Model** and **Tool node** – the loop inside an AI agent, drawn as blocks so each part can be seen and edited.
     *Model* makes one call over `state.messages` with the ticked tools attached; *Tool node* runs the calls the reply
     asked for (LangGraph `ToolNode`) and adds the results to `state.messages`. Wire Start → Model → *Conditional* with
     the rule `state.messages[-1].tool_calls` → Tool node → back to Model, and the default branch onwards; tick the same
     tools on both. The user message is added when a turn starts, not when the run comes back from the tools; the output
     key gets the final answer. The Model block has the model, temperature, reasoning, guardrail and history settings;
     summarising, fallback models and a model-call limit per turn; the Tool node has **ask first** and a tool-call limit
     per turn, and its tools may read the state. **Expand into a loop** on an AI agent draws it this way (it says why
     when a setting of that agent has no place in a loop: handoffs, sub-agents, structured answer, extra context keys,
     continuing its conversation, clearing old tool results). Handoffs and sub-agents stay AI-agent only, and a tool
     node takes no timeout. A loop written with `ToolNode` imports as these blocks. In mock runs the model calls one
     tool once per turn.
   * **Conditional** – branches named and ordered by you, decided either by Python rules over
     `state.key` or by a model that reads each branch's description. A branch may have several destinations:
     hold **Shift** while dropping a connection on its port to add one (a plain drop re-routes the branch); the
     chosen branch then runs all of them in parallel (exported as a `lambda` over the router that lists their
     `path_map` keys, `branch:node`, which Relay reads back on import).
     A router that asks a model can also **choose several branches**, or **hand out tasks**: name a state key, and the
     model gives each branch it picks one or more tasks; its nodes run once per task (`Send`) and read it there.
     **Once for each item of a list** (map-reduce, LangGraph `Send`): name the list's state key and the key each run gets its item
     under; the first branch's nodes then run once per item, all at the same time, each with the whole state plus its item, and the
     second branch is taken when the list is empty. *What each run receives* can replace that with a Python dict built
     from `item` and `state.<key>` (only state keys reach the node). Give what the workers write a reducer (e.g. “list (each node appends)”) so every
     run's result is kept; validation names a key that has none.
   * **Tool / Update state / Human input** – the Python body, the keys to set, or the question to ask. An Update-state node
     can also **pick the next node itself** (LangGraph `Command(update=…, goto=…)`): tick *Pick the next node here*, add
     branches with conditions (checked on the state before its update; the last is the default) and connect each output.
     A **Tool node** can pick the way too: tick *The code picks the next node* and return `Command(update=…, goto=…)`,
     or `goto=[Send(…)]` to run a node several times. Connect every node it may name; those lines are dashed, marked
     *goto*. Handoffs are drawn as dashed *hands off* lines.
   * **Sub-agents (agent as a tool)**: *Agents it may ask* on an agent gives it one `ask_<agent>(task)` tool per chosen
     agent. The asked agent starts with an empty conversation, returns only its answer and writes nothing to state, so its
     reading stays out of the caller's context. Give it a *When to ask it* text; one that only gets asked needs no edges.
     It can ask further agents (no cycles), but cannot hand off or have “ask first” tools. In the run log, open the turn with the `ask_` call to see
     the sub-agent's own model and tool calls nested under it. In mock runs an agent whose prompt names an `ask_` tool calls the first one named.
   * **Agent handoffs**: *Can hand off to* on an agent gives it one `transfer_to_<node>(task)` tool per chosen node. Calling
     it ends the agent and the run continues at that node, with the task in the agent's output key (`Command(goto=…,
     graph=Command.PARENT)`); a node reached only by handoffs needs no edge. Tell the agent in its prompt when to hand off.
     In mock runs an agent whose prompt names one of its handoff tools calls the first one named.
   * AI agent – "Context from earlier steps": tick the outputs of other steps (for example the preflight's report) and they are added under the message as labelled sections, left out while empty.
   * AI agent – **Answer with fields**: give the agent a structured answer (fields of type str, int, float, bool,
     list[str], a choice (`enum:pass|fail`), object or list[object], each with an optional description and able to be
     optional; `address.city` is a field inside the object `address`). The model answers through a tool with exactly those fields
     (LangChain `response_format`) and the output key holds them as a dict, so a router rule can read
     `state.judgement["score"]`. Without fields the answer is text. Mock runs fill each field with a placeholder.
   * AI agent – **Fallback models**: when a model call fails (an outage, a rate limit after its retries), the same call
     goes to each listed model in turn (`provider:model` or `$VARIABLE`; LangChain `ModelFallbackMiddleware`). None on
     the node = `LLM_FALLBACK_MODELS` (comma separated; Add variable → *Fallback models*); unset = no fallback. In mock
     runs a model whose name contains `unavailable` fails, so the fallback can be tried offline.
   * AI agent – **Limits and request options** (folded under the model): model calls and tool calls per run, longest
     answer (tokens), timeout, retries, top_p and seed. A value set there wins; 0 / unticked reads the variable named next
     to it (`LLM_MAX_MODEL_CALLS`, `LLM_MAX_TOOL_CALLS`, `LLM_MAX_TOKENS`, `LLM_TIMEOUT`, `LLM_MAX_RETRIES`, `LLM_TOP_P`,
     `LLM_SEED`); unset there too = no limit / the provider's default. LLM routers use the same request options.
   * AI agent – **call limits**: `LLM_MAX_MODEL_CALLS` ends an agent's run after that many model calls; `LLM_MAX_TOOL_CALLS`
     refuses tool calls past that many in one run (LangChain `ModelCallLimitMiddleware` / `ToolCallLimitMiddleware`). Unset = no limit
     (Add variable → *Limit model and tool calls per run*). Complements the GUI loop auto-stop for CI runs.
   * AI agent and Tool node – **ask first** next to a tool (or an MCP server, which then asks for each of its tools): every call of that tool waits for your approval
     (LangChain `HumanInTheLoopMiddleware` in an agent). The Run tab asks "Approve the tool call …?" with **Approve**
     and **Reject** buttons (what you typed is the reason for a rejection); several calls in one turn are answered one
     by one, then **Send choices**. You can also reply `approve` (or `yes`), `{"args": {...}}` to run it with other
     arguments, or anything else to reject it (the model reads your reply as the reason). `relay_run.py run` stops with exit code 3 unless `--human file:answers.json` answers it
     (`{"<agent node>": "yes"}`); `--human default` rejects. In mock runs the agent calls such a tool once, so the step can
     be tried offline.
   * AI agent – **Summarise after** N tokens, **keeping the last** M messages: past that size older messages are replaced
     by a summary the agent's own model writes (LangChain `SummarizationMiddleware`, one extra model call each time).
     0 reads `LLM_SUMMARIZE_AFTER` / `LLM_SUMMARIZE_KEEP` (Add variable → *Summarise long conversations*); unset = never. N is compared with what the model was actually sent (the token count the provider reports, plus what was added since), so tool results already cleared do not count; a provider that reports no usage is judged by an estimate of the whole history. The summary is written from all older messages, the latest user message (the task) is kept word for word, the oldest tool output is left out of the summary request if the history would not fit in N, and a summary that comes back empty stops the run.
   * AI agent – "Keep last tool results": once a long tool-using run passes a token limit, older tool results are replaced by a short note before each model call, so the model stops re-reading every file it opened (off by default). A field left at 0 reads `LLM_KEEP_TOOL_RESULTS` / `LLM_CLEAR_AFTER` (Add variable → *Clear old tool results*), so one variable turns it on for every agent; a value on the node wins. Only results are cleared unless `LLM_CLEAR_TOOL_INPUTS=1`, which also empties the arguments of those calls (the text of old file edits and commands): smaller requests, but the model can no longer see what it sent.
   * AI agent – with *Keep conversation history*, *keeping at most* N messages (node, else `LLM_HISTORY_MESSAGES`;
     unset keeps all) removes older ones from `state.messages`. It replaces the whole list, so a node that writes the
     history beside another one never trims (a number set on it is reported as a problem).
   * AI agent – **Guardrails**: personal data (`email`, `credit_card`, `ip`, `mac_address`, `url`) is redacted (or
     masked, hashed, refused) in every message the agent's model is given or answers with, and a regex can stop the run.
     Node, else `LLM_PII_TYPES` (comma separated) / `LLM_PII_STRATEGY` / `LLM_BLOCK_PATTERN`; unset = off. Tool-call
     arguments, structured answer fields and the history the node writes are covered too, LLM routers follow the
     variables, and the named kinds are also redacted from run logs, saved runs, CI output and Langfuse traces (no live
     text then). State keys keep what a run was given.
   * A loop can end itself before LangGraph's recursion limit: a rule such as `state.remaining_steps < 3` declares
     LangGraph's managed `RemainingSteps` value.
   * Subgraph – runs another Relay project **folder**, or a single `.relay.json` file, as one step. Its path is
     relative to this workflow's folder (*Choose folder…* / *Choose file…*; double-click the block or *Open in a tab*
     edits it). The run log shows each step of the subgraph under the block. *Passed in* fills the subgraph's keys from this workflow's,
     *Taken back* copies its results into this workflow's keys; with no rows, every key both workflows have goes both
     ways. The subgraph starts from its own initial values and shares the run's checkpointer. Exported Python embeds
     the subgraph's generated module, so the file stays standalone. The runtime loads the folder when the run starts,
     and refuses a missing folder or a subgraph that leads back to the workflow (a cycle). Ship the subgraph's folder
     with the project. `requirements.txt` lists what subgraphs need too; an existing file is never overwritten, so add
     new packages to it yourself.
   * Any block – *Reliability & debugging*:
     * retry attempts; with them, the first wait, the backoff, the longest wait, exact waits (no jitter), and which
       exceptions are retried (`ValueError`, `httpx.HTTPError`; empty = LangGraph's default);
     * **Cache results for the same input**, kept for N seconds (0 = no expiry). The cache is in memory
       unless `CACHE_URL` names a SQLite file (`sqlite:cache.db`, needs `langgraph-checkpoint-sqlite`) or Redis
       (`redis://…`, needs `redis`); runs started in Relay always use memory. A durable cache keeps serving old
       results after you edit a node, until they expire;
     * **Run last**: the node waits for every other branch (`defer=True`);
     * **Timeout (s)** (not for human input): a slower call fails with `TimeoutError`, which retries and *On
       failure go to* handle like any error. Async code is cancelled. Synchronous code (an agent, a plain Python
       step) cannot be stopped: Relay stops waiting and the call finishes in the background, its result unused. It
       never keeps the process alive at exit;
     * **Async code** (Python steps): the step is an `async def` and may `await`. The graph still runs
       synchronously, so `app.invoke()` keeps working on exported modules;
     * **On failure go to** another node or End: after its retries, the error is written as
       `node: ErrorType: message` into a state key (`error` by default) and the run goes on there instead of failing.
       The node's own edges are skipped;
     * pause-before / pause-after breakpoints.

     Unset values mean LangGraph's own defaults. They are per node, not environment variables, because they describe
     the graph, not the place it runs in. The timeout is Relay's own (`_bounded`), not LangGraph's `TimeoutPolicy`,
     which works only when a whole graph runs with `ainvoke` / `astream`.
5. **State & tools** tab: the state schema (with reducers such as chat messages, lists that each node appends to, dicts that
   merge, numbers that add up: any `Annotated[type, reducer]` type works; nodes that run in parallel and write one key need one, and
   validation names them), the tools agents may
   call (`@tool` functions, with one editable row per parameter: name, type, default; a parameter without a default is required; presets included); each tool folds to one line with its chevron, and *Collapse all* / *Expand all* fold the whole list, the checkpointer and recursion limit, and a live preview
   of the generated Python.
   A tool card's **Options** (also in the tool library editor):
   * *What the model is told about each parameter*: a description per parameter, written as
     `name: Annotated[type, "description"]`, so it is part of the tool schema the model sees.
   * *Reads the workflow state*: the body gets `state`, a copy of the workflow state as it was when the agent was
     called (`state.get("ticket_id")`). The model never sees it; changing it changes nothing.
   * *Return errors to the model*: an exception in the body becomes the answer `error: Type: message`, so the model
     can try again instead of the run failing.
   * *Async body*: the tool is an `async def`, so its body can `await` an async client (`httpx.AsyncClient`, an
     async SDK). Agents call it like any other tool: a synchronous entry runs the coroutine to its end.
   * *Writes state keys*: the body calls `_write_state("key", value)` and the value is saved to that state key after
     the agent or Tool node (the last write wins; lists are joined).
   * *Returns (content, artifact)*: the model reads the first value, the message keeps the second.
   * *Classes for the parameters*: Pydantic models or enums, with their imports, used as parameter types.
   A tool that reads or writes the state, or has an async body, is always written inline, also in Package mode.
   **MCP servers** (State & tools, below the tools) are a second tool source: a `stdio` server is a command Relay
   starts (arguments one per line), an `http` server a streamable-HTTP URL. An agent enables a server in the inspector
   and gets every tool it offers, or only the ones listed under *Only these tools*. Needs
   `pip install langchain-mcp-adapters` (the project's `requirements.txt` lists it). `RELAY_MCP_TIMEOUT` (seconds) limits how long a server may take to list its tools or answer a call; unset, there is no limit. Keys stay out of the project:
   a stdio server gets the variables you **name** (plus PATH and HOME), an http header value may contain `$VAR`
   (`Authorization: Bearer $GITHUB_TOKEN`), read when the run starts; the Production check lists them. The server's
   tools are listed once per run; each call opens its own session, unless *Keep one session for the run* is ticked
   (for servers that keep state). *Let agents read its resources* and *use its prompts* add the tools
   `<server>_read_resource` and `<server>_get_prompt`. **List tools** starts or contacts the server and shows what it
   offers, with a checkbox for each. OAuth sign-in and sampling are not supported.
   **+ Add tool…** also offers ready-made *Project files* tools for coding agents: **List directory** (`list_dir`), **Read file**
   (`read_file`, numbered rows, 300-line windows, several files or ranges in one call with `ranges`), **Search files (grep)** (`grep`, regex with globs and context),
   **Git diff** (`git_diff`, uncommitted changes including new files; an answer longer than `RELAY_GIT_DIFF_CHARS` says which `start_line` to call again with for the rest; a file whose change has more than `RELAY_GIT_DIFF_LINES`
   (default 3 000) changed lines is left out and named, so a huge new file is not read whole before the output cap applies;
   ask again with `paths=[...]` for one of them) and **Edit file** (`edit_file`: replace text, replace lines you
   have read, or insert lines; `edits` makes several text replacements in one file in one call, all or none; stale line numbers are refused, CRLF files and permissions are kept, writes are atomic) and **Write file**
   (`write_file`: create a file or replace it completely; replacing a long file with a fragment is refused unless `allow_shrink` is set).
   They work inside the project directory (`RELAY_PROJECT_DIR` from Environment or the shell; by default the folder of the saved `.relay.json`, or of the imported `.py`): paths outside it, `.git` and secrets files (`.env`, `*.pem`, …) are refused,
   and failures come back to the model as `error: …` text. They are adapted from a coding-agent framework and are ordinary tools of
   the workflow, so you can edit their code here. `edit_file` and `write_file` change files: give them only to agents that should.
   `read_file` and `grep` stay in the project folder unless `RELAY_READ_ROOTS` names more folders they may read, such as
   your dependencies' sources (`~/.cargo/registry/src`; absolute or `~` paths, separated like `PATH`). Writing tools never
   use them and secrets files stay refused. What an agent reads there is sent to the model provider, so name only source
   folders, never your home folder.
   **Run shell** (`run_shell`) runs a command in the project directory with a policy: git is read-only,
   network / GitHub / privileged tools (curl, gh, ssh, sudo) are refused, destructive commands outside the project, `cd` out of it, secrets files,
   `.git` paths (its config can hold tokens; `git status`, `diff`, `log`, `show` are fine), a recursive `grep` / `rg` that would read `.git` or a secrets file
   (add `--exclude-dir=.git` and `--exclude=...`, or use the grep tool), `ps` environment flags (`ps eww`, `ps auxe`, `ps -E`)
   and `/proc/*/environ`, and commands that change files (`sed -i`, redirects, `cp`) are refused, API keys and tokens are not in the command's environment, and a long
   output keeps its start and end (progress lines dropped). Git history is not filtered: a secret file that was committed can still be shown by `git grep` or
   `git log -p`, so keep secrets out of the repository. Tune it in the Environment table: `RELAY_SHELL_TIMEOUT` (default 180 s),
   `RELAY_SHELL_MAX_TIMEOUT` (900 s), `RELAY_SHELL_KEEP_ENV` (variables the command may see), `RELAY_SHELL_DENY_EXTRA` (regexes to refuse),
   `RELAY_SHELL_POLICY=off`, `RELAY_EDIT_REPEAT` (default 3, 0 = off: how many edits in a row may change only the numbers of the same lines of a file, such as a renumbered debug print, before `edit_file` refuses the next one), `RELAY_SHELL_REPEAT` (default 3, 0 = off: a command (one of the last few) that gave the same output that many times gets a "stop repeating" note; in a git repository, after that many runs with no file changed, whatever the output, it is not run again until a file or the command changes; another temporary file name does not count as a change).
   A command with `\"` outside quotes (escaped twice by the model) is not run: the answer says to write plain quotes. A pipeline that hides an error behind `exit code 0` gets a note. The policy is a guard rail for a model that makes mistakes, not a sandbox.
   A third group, **Code graph**, adds **Code explore**, **Code search**, **Code node**, **Code calls** and **Code tests** (`code_explore`,
   `code_search`, `code_node`, `code_calls`, `code_tests`): questions answered from the project's CodeGraph index (symbols, source, callers,
   impact, which tests to run). They need the `codegraph` command. When the project directory has no index, the first query builds one
   (`codegraph init`, kept out of git); an existing one is brought up to date (`codegraph sync`, well under a second) before
   each query, so the answers include edits made by the file tools.
6. **Save** (`Ctrl/Cmd+S`) writes the workflow into its **project folder**; **Export** writes a runner project (below) or a runnable LangGraph module.
   A project folder holds `relay.workflow.json` (the workflow; nodes are addressed by name), `relay.layout.json` (positions only), the prompts, notes
   and tool code as text files (`prompts/`, `nodes/`, `tools/`) and `runner/relay_run.py`, a single-file runner that parses the workflow and runs it
   with no Relay installed: `python runner/relay_run.py run relay.workflow.json` (also `validate` and `graph`; the workflow file is a required argument,
   every variable it needs comes from the environment, and a human-input node stops the run with exit code 3 unless `--human file:answers.json` answers it).
   **Durable checkpoints:** set `CHECKPOINT_URL` (Add variable → *Durable checkpoints*; secret, a Postgres URL holds a password) to `sqlite:PATH`
   (or a path ending in `.db`; the project's `requirements.txt` lists `langgraph-checkpoint-sqlite`; an exported `.py` module needs it installed by hand) or `postgresql://...` (`pip install langgraph-checkpoint-postgres psycopg[binary]`).
   A run then prints its `thread id` (a new one per run unless you pass `--thread-id`), and one that stopped for human input can be finished later,
   by another process: `python runner/relay_run.py run relay.workflow.json --thread-id ID --resume --human file:answers.json`. Unset keeps
   checkpoints in memory (only when the graph needs them); `memory` asks for that explicitly. The exported Python module reads the same
   variable (and takes a thread id as its second argument). Runs started in Relay ignore it: their checkpoints stay in memory.
   Edit any of those files in your editor: Relay notices within a second and reloads them. When the tab has unsaved changes it asks: **Review changes…** shows every difference side by side (your tab on the left, the disk on the right). Changes only one side made are taken from that side already; where both changed the same place you choose, then **Apply**. The result is not written until you Save. Or take everything from the disk (*Reload from disk*) or keep your version (*Keep my changes*).
   **Export > Save and update runner** replaces the runner by the one your Relay carries; `runner/requirements.txt` is only written when missing.
   A new folder also gets `README.md`, `.env.example` (names only) and `.gitignore`, written once and then yours. The New dialog can add a **GitHub Actions
   workflow** (`.github/workflows/<name>.yml` at the repository root): a `smoke` job validates and runs the workflow with the offline mock model and no secrets (safe on pull
   requests), and a manually started `run` job receives the repository secrets and variables the workflow names and the text you type, passed as an environment
   variable. Export > *Add GitHub Actions workflow* and *Add langgraph.json* (serves the graph with `langgraph dev`) do the same later; neither overwrites an existing file. To serve it: `pip install -U "langgraph-cli[inmem]"`, copy `.env.example` to `.env`, then `langgraph dev` in the project folder (Python 3.11 or newer). The server brings its own persistence. A `langgraph build` image has not been tried: check that it holds `relay.workflow.json`, which sits outside `runner/`.
   Run in Relay builds the graph with that same runner code (from the workflow on screen, unsaved edits included), so what you test is what CI runs; the Run tab says which runtime it used. Set `RELAY_RUN_MODE=codegen` in the environment Relay starts in to run the generated Python module instead.
   `.relay.json` single files still open and save as before.
7. **Run workflow** (`Ctrl/Cmd+Enter`; the button, and the **Mock | Live** switch sit at the right end of the tab row, so they are there on every tab, and the button becomes **Stop** while a run is going) generates the module and runs it with your Python
   (needs `pip install langgraph langchain langchain-anthropic`, or the provider you use; which Python is chosen in **Settings > Python**,
   and the **Python (this tab)** option under Run > Run options overrides it for one tab. Automatic, the default: a `.venv` or `venv` in the project folder or up to four folders above it, else `python3`, and the
   Run tab's "Python" line says which one and why). The **Run**
   tab shows each node's result live, asks you when a Human input block pauses, and badges the nodes
   on the canvas. The **Mock | Live** switch (Mock is the default) decides whether the run uses an offline fake
   model without an API key, or real models using the API keys from the Environment section (see below) or
   your shell. Relay remembers your choice when you restart. The log shows one line per model call and its tool
   calls, opens the details on a click, and folds the earlier turns of a long loop into one row.
   A strip of figures shows the model and tool calls, the total run time (with the run's state and the model's share of
   the time), input tokens (with the cached part when the provider reports it), output tokens (with the reasoning part)
   and how fast the prompt grows. The strip is always on the Run tab and updates as a run goes. A dot on the **Run** tab
   shows the run from anywhere: pulsing yellow while running, an amber ring while waiting or paused, then green
   (finished), red (failed) or grey (stopped); hover it for the status and time. A run that waits for your reply also
   says so beside **Mock | Live**.
   Under the header a row of node chips filters the log to one node. When one node keeps repeating a tool call (the same
   call again, or one that differs only in numbers or temporary file names and returns the same result), or a
   model call takes far longer than usual, a band says so; *Auto-stop on repeats* (Settings > Run) can end the run
   after 5, 8, 12 or 20 repeats.

   **A node can publish its own progress:** a Python step (or tool) calls `get_stream_writer()` and writes any value,
   e.g. `write = get_stream_writer(); write({"page": 1, "of": 20})`. It shows in the Run tab as an `event · …` line under
   the running node (outside any node when none or several run), is saved with the run, and is scrubbed like all
   output. `relay_run.py run` prints one line per event and `--events` keeps the whole value. LangGraph does not say
   which node wrote it, so with parallel nodes the line stays outside every node.

   **A model's reply appears while it is being written:** under the running node, *model is writing…* shows the text
   as it arrives, and the finished answer replaces it.
   * The live text is cleaned of secrets like the rest of the log.
   * It is not saved in run history; the finished answer is.
   * Streaming happens only in Relay's own runs. `relay_run.py` and the exported module call models normally.
   * Set `RELAY_STREAM_TOKENS=0` in the environment Relay starts in to turn it off. Do this, for example, for an
     OpenAI-compatible server on a custom base URL: LangChain does not ask such servers for token usage while
     streaming, so the token figures would read 0.

   *Use Responses API* (Run options, Live runs) makes OpenAI and Azure OpenAI models created with `init_chat_model` use OpenAI's Responses API; your choice is remembered, and code that builds `ChatOpenAI(...)` itself is unchanged. Everything the run prints passes a scrubber first: values of secret variables,
   common key formats, `password=…` and private keys are replaced by `••••••` before they reach the log.
   **Chat and final answer.** The left side of the Run tab is a chat: type what you want done and press *Send* (Enter;
   Shift+Enter for a new line). The text fills one key of the input state (*Sends as:*; by default a text key no node
   writes, else `messages`), the other keys keep their values, and *{ } State* shows the whole JSON. When the run ends
   its answer appears there, drawn as Markdown (*Copy* gives the source text; links show their address and are not
   opened, images are not loaded). *Shows:* picks the state key taken as the answer; automatic is the last text a node
   wrote, else the last AI message. Both choices are saved with the workflow. A human-input question is answered in the
   same box. While it runs, the reply of the answering node (one that leads to End, or writes the *Shows:* key) appears as
   it is written. Each message is a new run; *Memory:* picks the state key that gets the earlier requests and answers
   (saved with the workflow). `messages` is read by agents that keep conversation history and by Model blocks, a text key
   only by a prompt that names it, such as `{state.history}`. It is on by itself only when the request goes into
   `messages`, and *Clear* forgets what was said.
   **Run viewer and activity.** The chart button at the right of the tab row (`Ctrl/Cmd+Shift+R`) opens an overview of
   one run, the one going now or a saved one. *Open activity* (or a row of *Recent activity*) shows every step: passes,
   model calls, tool calls, waits and errors with their times. Select one for all that was recorded about it (prompts,
   reply, tool input and output, tokens, exit code, state update); filter by Model, Tools or Errors, or search (`/`)
   the titles and texts. `Up` / `Down` move, `Right` / `Left` open and close a pass, `E` goes to the next failed step.
   A live run is followed: the newest step stays selected until you pick another or scroll up (*Follow* or *Jump to
   latest* turns it back on). *Export* saves the whole run, with prompts and tool output, as a Markdown file (secrets
   are masked as on screen). `Esc` clears the search, then goes back, as *Overview* does. With Langfuse as the source the steps come from the trace; very long texts are cut there, and *Profile* in the header chooses which profile's Langfuse address and keys are read (the tab's until you pick one; the workflow's own values still win). Langfuse v4 servers in events-only mode are supported. Relay records prompts, replies and tool results whole, so run files can get large: delete the runs you
   do not need in History. Past 64 MB a run file keeps every step with its texts cut to 600 characters. Runs saved by
   earlier versions hold only the start of long texts. A run of the project folder (CI) still logs 600 characters unless
   `RELAY_EVENT_CHARS` says otherwise (0 = everything).
   **History, timeline and compare.** Every run is saved (after the scrubber) in a hidden `.relay/runs` folder next to
   the project (the last 30; the folder ignores itself in git). *History* on the left (folded until clicked) lists them with outcome, time,
   calls and tokens: *Open* shows a saved run as if it had just run (log, result, node colours on the canvas), *Compare*
   measures the run on screen against it (totals, per node, final state; less time and fewer tokens count as better).
   Tick runs (or *Select all*) and press *Delete n*, then *Yes, delete*, to remove them from the disk for good; the run
   still being recorded can't be ticked.
   *Timeline* draws one lane per node with a bar per execution and a mark per model call, tool call and error; click a
   bar to open it in the log. A band names a failed or waiting node and offers *Show in log*, *Copy error*, *Run again*.
   *Export trace* saves the structure of the run (no prompts or tool output) as one JSON file to share.
   **Pause, step and retry.** *Pause* (next to Stop, on every tab) holds a running workflow before its next step; a node that
   is running finishes first. While it is held, the log shows the state so far and *Step* runs one step and holds again,
   *Continue* lets it go on. Run options → *Pause after each step* holds the next run before its first step. After a run has
   ended (finished or failed, not stopped), hover a node in the log and press *Retry from here*, or *Retry from <node>* in
   the red band: the workflow is read again (so your edits count, and so is the Environment table) and runs on from the
   state saved just before that node; the steps before it are not repeated. A retry is a run of its own in the history.
   It needs the Python process of the run, which stays alive until you start another run, open a saved run or close the
   tab, so a saved run from an earlier session can't be retried, and the retry must use the same Mock / Live mode.
   Relay gives a graph without a checkpointer an in-memory one for this (`RELAY_CHECKPOINTS=0` in the Environment turns
   Pause and Retry off); all steps' states are kept in memory while the process lives.

### Example: `workflows/dev_pipeline.relay.json`

A ready-made preflight → developer → tester → reviewer → finalizer workflow (open it with **Open**). Preflight
sends invalid requests straight to the finalizer; the tester and the reviewer can send work back to the developer.
The tester sends it back only for a failure or a fix the source needs: `STATUS: pass_needs_seam` (tests pass, some
behaviour can't be reached by a test) goes on to the reviewer, who decides whether that gap must be closed.
Each agent's prompt names the tools it has and which to use for what: `code_explore` to find code, `read_file`, `grep` and
`git_diff` to read, `edit_file` / `write_file` to change files, and `run_shell` only for builds, tests and `git status`. Keep
the prompt in step when you change an agent's tools: models otherwise fall back on shell commands. The user messages already
pass the right state keys between agents.

### Environment variables and the default model

The **State & tools** tab has an **Environment** section with two lists:

* **This workflow**: saved in the project file; use it for a base URL or model that belongs to one
  workflow (for example `OPENAI_BASE_URL`).
* **Global**: stored on this computer in `~/.relay/settings.json` (every system; on Windows `~` is your user
  folder), readable only by
  you, and applied to **every run from every tab**. Use it for `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, ...
  The file holds the keys as plain text: do not print or paste it. `relay --show-settings` prints it without
  secret values. The **Fetch a URL** preset reads http and https only and refuses link-local (cloud metadata) addresses, redirects
  included; a workflow that still has an older copy of it, or of the **Calculator** preset (since removed; it had no limit on number size), is flagged when opened. `run_shell` refuses commands that name Relay's settings folder and `.git` paths, and the file tools refuse to read, search, diff or write Relay's own `settings.json` (a guard rail, not a sandbox). Committed secrets stay visible to `git grep` / `git log -p`.

The **Settings** tab (the gear at the right end of the tab row, or `Ctrl/Cmd+,`) holds what belongs to this computer: where the
settings file is (with *Reveal* and *Export without secrets*), the **Profiles** (variables, secrets, Mock / Live, Python per setup), the list of **Python** interpreters (add by path, *Detect*, *Verify*
reads the version and whether langgraph and langchain are installed; Relay installs nothing into these), **Relay's environment** (see below), the auto-stop limit, what **new
workflows** start with (default model, recursion limit, checkpointer) and a list of **Files** Relay keeps for you.

**Relay's environment** (Settings > Python) is a virtual environment in your home folder, `~/.relay/venv`, for local runs. The page lists the packages first (the open project's
`runner/requirements.txt`, completed with what the workflow's models and tools need); *Create environment and use it* makes it with Python 3.10 or newer (found automatically, or the one
you name), installs them with `pip` and chooses it as the selected profile's Python. Press it again to add what another workflow needs. The output is kept in `~/.relay/venv-install.log`.
Installing a package runs its code, so read the list first for a project you did not write. The `relay-tools` package is not installed: Relay provides it to local runs itself.

The **Tool library** (Settings > Tool library) keeps tools on this computer, one file each, with a version that goes up on every save. *Add tool…* in State & tools offers them under "From my library": the
workflow gets a **copy** (so it still runs without the library) that remembers where it came from, and its card says whether it is up to date, edited here, or has a newer version in the library, with
*Update*, *Save to library*, *Revert*, *Show changes* and *Detach*. **Tool source** (State & tools): *Package (relay_tools)* makes the exports, CI and runs import those tools from a Python package
instead of embedding their code; *Build tool package…* (Settings > Tool library) writes that package (`relay-tools`, one module per tool) for you to publish, and local runs build it for themselves. **Workflows** on the same page lists the saved workflows you opened or saved here, which of their tools are out of date, and *Update* / *Update all* replaces the copies nobody edited (a workflow open in a tab is updated from its tab). From a terminal or CI: `relay --check-tools PATH...` prints what is out of date and exits 1 when something is (a gate for a pipeline), `relay --update-tools PATH...` replaces the untouched copies and rewrites only the files that change; PATH is a project folder, a `.relay.json` file or a folder to search, `--library DIR` adds a library folder. The ready-made tools are the read-only *Starter tools*; duplicate one to make it yours. A folder you add under *Library folders* can live in git.

**Team sharing** (Settings > Team sharing) moves tools and MCP servers between people. The page has the **MCP servers on this computer** (the MCP library: *Save this workflow's servers here* copies a workflow's servers into it, *Add to this workflow* copies one back and declares the variables it reads in Environment, without a value), a **share file** path, **Export** and **Import**. *Export* writes the library tools and servers you tick into one JSON file (`relay-share.json`, format `relay-share`); put it in a folder or repository your team shares. *Import* reads it first and shows a preview: every entry is *new*, *same as yours*, *differs from yours* or *can't import* (with the reason, e.g. a bad name). New entries come in; an entry you already have is left alone unless you choose *Replace mine* (the tool's revision goes above both copies, so workflows holding the old one show "newer in library") or *Keep both* (the import gets a free name such as `lookup_2`). Importing the same file again changes nothing, so it doubles as a sync. The file holds no secret values: tools name the variables they need, servers name the variables they pass on or read (`$GITHUB_TOKEN`), and a literal secret is never written: a header with a secret-looking name (or a value shaped like a key) is exported as `Bearer ${AUTHORIZATION}` with a note saying so, and a password or key in a server URL is left out. The same literal is reported as a problem that stops a run, and Save writes the workflow without it. Exporting into a file that already exists **keeps what is in it**; if a tool or server you export has the name of a different one in the file, the page asks first: *Replace the one in the file*, or *Export mine under another name* (you type the new name), and the export button stays off until each clash is decided. A file that is not a share file is never overwritten. Tool code and server arguments are exported as written, so look them over before you share the file. The output is sorted and has no timestamps, so a file in git shows only real changes.

The starter tools of *Add tool…* (the project file tools, `run_shell`, the code graph tools) are versioned too: a copy in a workflow remembers which version of Relay's template it is. When Relay's template changes, the tool's card says "v3 is available" with **Update to v3** and **Show changes**; a copy you have not edited is brought up to date when you open the workflow (the toast says which tools moved from which version to which; the tab is marked unsaved and nothing is written until you save, so a git diff shows the change, and closing without saving undoes it); a copy you edited is never replaced without a click (**Revert**, or **Save to library** to keep your version). Tools from your own library are not refreshed automatically: they show **Update**. A workflow saved before this existed is linked when it is opened, if its tools are exactly a version Relay shipped; a tool that has a template's name but differs gets **Link to Relay's template**.

**Variables this workflow uses** (State & tools, below Environment) is the workflow's contract with production: the variables you declared plus the keys and
model names its agents imply. Give a declared one a description and mark it *optional* (both are saved with the workflow, never a secret value). *Check against profile* shows,
for each variable, whether that profile provides it, whether only the workflow has a default, or whether production has to set it; the buttons copy `.env.example` (with the
descriptions), `requirements.txt` and the `env:` block of a CI job.

**Profiles** (Settings > Profiles) are the sets of values a local run gets. *Default* holds the shared list of variables
(name, secret flag, required flag) and its own values; **every other profile gives its own value to each one**, as a value, *Same as
Default* (a link), *From shell*, or *Not set*. A variable that is new starts Not set in every profile but the one it was typed in, so nothing
is inherited by accident; *Fill from Default* links the plain ones in one click (secrets one at a time), and *Copy of…* starts a profile
from a snapshot of another. A profile can also have variables of its own, and *Share with all profiles* moves one to the shared list. A profile sets Mock
or Live, the Responses API and a Python too. Each tab runs with the profile chosen next to **Mock | Live** (a new tab starts with the one chosen last; the chip is labelled *Runs with* and its tooltip explains what a profile is and what "n not set" counts), a
real run warns about required variables that are Not set, and the Run log and History name the profile. *Effective environment* shows what a run
would get and where each value comes from (secrets masked), and *Import a .env file…* fills a profile from one. A workflow's own
value overrides the profile's, for every variable (`RELAY_PROJECT_DIR` belongs to the workflow, not a profile); the profile overrides the environment Relay was started
from. The settings file is "version 2": an older file is read as Default's values and rewritten in the new format at the next save, and keys this version does not know
are kept. Set `RELAY_CONFIG_DIR` to keep the file elsewhere. `~/.relay` also holds your tool
library, the run history of unsaved workflows and Relay's Python environment. Earlier versions used
`~/Library/Application Support/Relay`, `%APPDATA%\Relay` or `~/.config/relay`: that folder is moved into `~/.relay`
at the first start (not if `~/.relay` already has its own data; if the move fails the old folder stays in use and
`relay` prints why). "Add variable…" offers presets (OpenAI key + base URL, Anthropic, Groq, Gemini, `LLM_MODEL`). Mark a
variable **secret** to mask it: secret values are never written to the project file or to exported Python
(the generated code only reads `os.environ`; the module docstring lists the variable *names*). "Copy
.env.example" gives you the names for your own `.env`.

**Design rule:** Relay never hardcodes settings for you. Anything that needs a value (keys, base URLs, model,
tracing options such as `LANGFUSE_FLUSH_INTERVAL=1` for faster Langfuse uploads) is a variable you set in the
Environment table; the runner and the generated code only read it.

**One provider for every agent:** the workflow's **Default model** (State & tools → Workflow) is used by every
agent and LLM router whose own model field is empty. It defaults to `$LLM_MODEL|anthropic:claude-sonnet-5-5`,
meaning "read the model from the `LLM_MODEL` variable, else use Claude Sonnet". Set `LLM_MODEL=openai:gpt-4o`
(plus `OPENAI_API_KEY`, and `OPENAI_BASE_URL` for a compatible server) and all agents switch provider. Any model
field accepts `provider:model`, `$NAME` or `$NAME|fallback`. Before a real run Relay lists keys that look
missing for the providers in use.

**Tool choice, parallel calls and provider arguments:** `LLM_TOOL_CHOICE` (`auto`, `required`, `none` or a tool name), `LLM_PARALLEL_TOOL_CALLS` (`1` / `0`) and `LLM_MODEL_ARGS` (a JSON object passed to the provider's chat model, such as `{"presence_penalty": 1}`), or the same settings on an AI agent or Model node, which win. A forced choice (`required` or a tool name) holds until the first tool result, so the agent can still answer. Keys and tokens are refused in a node's provider arguments.

**Output length, top_p and seed:** set `LLM_MAX_TOKENS` (output length), `LLM_TOP_P` (0 to 1) and `LLM_SEED` in the Environment table (Add variable → *Output length, top_p and seed*). A node can set its own (inspector: *Limits and request options*), which wins. Unset = the provider's default. Opt-in because not every provider accepts each option; a provider that rejects one fails the call with its own error.

**Model timeout and retries:** set `LLM_TIMEOUT` (seconds per request) and `LLM_MAX_RETRIES` in the Environment table (Add variable →
*Model timeout and retries*) and every model call, agents and LLM routers alike, is created with `timeout=` and `max_retries=`. Unset keeps
the provider's own defaults. The generated Python reads them with a small `_llm_options()` helper, so exported code behaves the same
outside Relay. This is the model-call level; a node's *Retry attempts* in the inspector re-runs the whole node.

**Routing on a status line:** a conditional rule can read `status(state.test_report) == "pass"`: it matches the report's `STATUS:` (or `VERDICT:`) line exactly, with no model call. Use it instead of an LLM router when the agent is told to start its answer with such a line.

**Looping agents:** tick *Continue its own conversation when a loop comes back* on an agent that a loop sends back (a developer after a failed test): the next visit continues where it left off instead of re-reading the same files. Its conversation is kept in `state.<ident>_conversation`.

**Nothing is hardcoded:** every setting that changes how a run behaves is an environment variable (the node's own value, when set, wins). Tool output budgets have fallbacks you can override: `RELAY_READ_FILE_LINES` (300), `RELAY_READ_FILE_MAX_LINES` (400), `RELAY_READ_FILE_CHARS` (19000), `RELAY_GREP_CHARS` (7700), `RELAY_GIT_DIFF_CHARS` (8000), `RELAY_GIT_DIFF_LINES` (3000), `RELAY_LIST_DIR_ENTRIES` (300), `RELAY_LIST_DIR_CHARS` (8000), `RELAY_GREP_HITS` (60), `RELAY_GREP_LINE_CHARS` (200), `RELAY_GREP_TIMEOUT` (30 s), `RELAY_READ_FILE_LINE_CHARS` (2000), `RELAY_READ_FILE_MAX_BYTES` (20000000), `RELAY_READ_FILE_RANGES` (8, entries in one `ranges` call), `RELAY_GIT_DIFF_SUMMARY_CHARS` (1500), `RELAY_FETCH_URL_CHARS` (4000), `RELAY_CODEGRAPH_MAX_FILES` (Code explore: 5), `RELAY_CODEGRAPH_CHARS` (per tool), and the CodeGraph timeouts `RELAY_CODEGRAPH_TIMEOUT` (query, 120 s) / `RELAY_CODEGRAPH_SYNC_TIMEOUT` (index sync, 120 s) (the fallbacks are the template's; the timeouts are not output budgets, so this is the one place a timeout has a fallback), `RELAY_SHELL_HEAD_BYTES` (16000) / `RELAY_SHELL_TAIL_BYTES` (48000).

**Reasoning effort:** `LLM_REASONING_EFFORT` (Add variable → *Reasoning effort*: `none`, `minimal`, `low`, `medium`, `high`, `xhigh`
or `max`) is passed to every model call as `reasoning_effort=`; an agent or LLM router can set its own in the inspector (*Reasoning
effort*), which wins. Unset keeps the provider's default. Reasoning tokens are most of a coding agent's output and output is the slow
part of a call, so a lower effort for routers and summary steps saves real time. A provider rejects a level it does not know (OpenAI:
`none` .. `xhigh`, Anthropic: `low` .. `max`).

**LLM routers:** a router's temperature is its own (inspector → *Set temperature*), else `LLM_ROUTER_TEMPERATURE` (Add variable →
*LLM router temperature*), else none, so the provider's default applies (it used to be a fixed 0, which models that reject a temperature
refused). Set `LLM_ROUTER_TEMPERATURE=0` for more repeatable choices. The router takes a branch when the reply, or its first line, is the
branch name (markdown and quotes around it ignored), or when exactly one branch name appears in it as a whole word. A reply that names no
branch or several takes the last branch and prints a line naming the reply (run log, or stderr of `runner/relay_run.py`): check the
router's instruction when you see it. When an agent writes a `STATUS:` line, a rule with `status(..)` routes without a model call.
*How to answer* replaces the closing line `Answer with exactly one of: {routes}` (`{routes}` = the branch names). *Answer through a tool*
makes the model choose with a tool call whose `route` must be one of the names, plus a one-line reason (LangChain
`with_structured_output`), so the reply cannot drift; the model must support tool calling.

**Watching a run:** while a workflow runs, the node being worked on pulses on the canvas with a spinner, and a
pill under it says what it is doing ("calling claude-sonnet-5-5 · 3.2s", "tool bash · 0.4s"). Finished nodes get a
green dot (hover for time, model and tool calls, tokens, output), a failed node a red one. The Run tab
groups its log by node: one row per node run (status, name, time, model and tool calls, tokens) that folds
first the system and user prompts the node's model was given (once per run of the node, secrets removed; also in saved
runs), then its model calls (reply, tokens; "prompt" shows what was sent), tool calls (input and output) and result. Prompt
and result entries start folded for every node (click their title to unfold one). Running
and failed nodes are open, finished ones folded (click a row, or "Expand all" / "Collapse all"). Code-like text scrolls sideways in its own block
(or wraps with "Wrap"); long output is cut with "Show more lines"; "copy" appears when you hover an entry.
Filter chips (All, Nodes, Model, Tools, Errors), a search box, "Follow" (stay at the newest line, with "Jump to
latest" when you scroll away) and "Copy log" are above the log. Run / Stop and the status sit in a bar at the top;
the input is folded once a run starts, and the divider between input and log can be dragged. The "Result" tab holds
the final state.

**Observability (Langfuse):** set `LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` (preset "Langfuse tracing" in
"Add variable…"; add `LANGFUSE_BASE_URL` (or the older `LANGFUSE_HOST`) for a self-hosted instance; the Run viewer needs one of them, Langfuse Cloud included) in Environment or in the shell that started
Relay, and install `langfuse` in the Python you run with (`pip install langfuse`). Every run from Relay is then
traced: nodes, LLM calls and tool calls. The State & tools tab (Observability) and the Run tab show whether
tracing is on. `RELAY_LANGFUSE=0` turns it off. A project folder's runner traces too. The exported `.py` module gets the
same handler only when the workflow declares `LANGFUSE_PUBLIC_KEY` in Environment, and attaches it when run as a
script; code that imports `app` passes its own callbacks. LangSmith needs nothing from Relay: set
`LANGSMITH_TRACING=true` and `LANGSMITH_API_KEY` and LangChain traces by itself.

The analysis of what LangGraph offers and what is built is in
[`docs/LANGGRAPH_CAPABILITIES.md`](docs/LANGGRAPH_CAPABILITIES.md).

## What works

| Area | Behaviour |
| --- | --- |
| **Node library** | Shown on the Graph tab only. Live search (`/` focuses it). Drag a card onto the canvas, or click it to drop a node at the centre of the view. The list scrolls when the window is too short for it; a new search starts at the top. |
| **Canvas** | Pan (drag the background, scroll, or the Pan tool), zoom (Ctrl+scroll, pinch, or the zoom box), fit-to-view, 16 px dot grid, snap-to-grid while dragging nodes, minimap (click or drag to move the viewport). *Auto-layout* arranges all nodes (*Arrange selection*, with two or more selected, only those); the *Top to bottom / Left to right* button turns the flow and arranges again (saved with the workflow, no effect on the code). Nodes show run badges (green = finished, amber = paused); hover a badge to see what the node produced, and how many times it ran in a loop. |
| **Nodes & edges** | Drag nodes. Drag from an output port to another node's input port to connect (the Connect tool lets you drag from anywhere on a node). Click an edge to select it. `Delete` removes the selection. Select several nodes with Shift/Cmd+click or Shift+drag on the background and move or delete them together; copy, cut, paste (also into another tab) and duplicate them; `Ctrl/Cmd+F` finds a node by name. |
| **Inspector** | Shown on the Graph tab only. Per-kind configuration forms (see above), renaming (the function name follows the display name for nodes made here), connections, last run output, notes. |
| **State & tools** | Edit state fields and types, tools, workflow name/description, checkpointer, recursion limit; preview generated code. |
| **Status bar** | Real validation: unconnected outputs, unreachable nodes, invalid or duplicate names, agents without model/output key, unknown tools, … |
| **Tabs** | Drag a document tab to reorder. |
| **New / Open / Save** | New workflow in a project folder you choose (or untitled); open a project folder, `.py` (LangGraph code) or `.relay.json` (`Ctrl/Cmd+Shift+O` opens a folder); save into the folder. Closing a tab or the window with unsaved changes asks first (`Cmd+Q` on macOS too; Quit in the Dock does not ask). |
| **Export** | A graph built here: a drop-down with *Runner project (folder)* / *Save and update runner* and *Python module (.py)* (a LangGraph module, asks where once). An imported graph: writes `<name>.relay.py` next to the original (never overwrites it). |
| **Debugging** | Pause, step and *Retry from here* on a run (IDE only). |
| **Light / dark** | Settings > Appearance > Theme: *Auto* (follows the system, also while Relay runs), *Light* or *Dark*, for every screen including the Run viewer and the app icon (window, macOS Dock, top bar); kept in the settings file. |
| **Text size** | Settings > Appearance > Text size: *Small*, *Medium* (the standard) or *Large*. The whole interface scales with the text; kept in the settings file. |
| **Run history** | Saved runs with timeline, compare, delete; a Run viewer for one run's steps (see *Run viewer and activity*). |
| **Profiles** | Per-setup variables, secrets, Mock / Live and Python, chosen per tab; *Use Responses API* for OpenAI models. |
| **Tool library** | Versioned tools on this computer, a `relay_tools` package mode, and team sharing of tools and MCP servers. |
| **Run** | Runs the workflow in a Python child process, streams node updates, supports human input, breakpoints, pause / step / retry from a checkpoint (IDE only, see *Debugging in Relay, running in CI*), Stop. |

Shortcuts: `Ctrl/Cmd+,` Settings · `Ctrl/Cmd+N` new tab · `W` close tab · `Ctrl+Tab` next tab · `O` open · `S` save (`Shift+S` save as) · `Enter` run · `Z` undo (`Shift+Z` or `Ctrl+Y` redo) · `C` / `X` / `V` copy, cut, paste · `D` duplicate · `A` select all · `F` find node · `V` select · `H` pan · `C` connect · `A` add node · `/` search · `Del` delete.

## Debugging in Relay, running in CI

A workflow runs in two places, built for different jobs:

| | **Relay (the IDE)** | **`runner/relay_run.py` (CI/CD, scripts, servers)** |
| --- | --- | --- |
| Purpose | Build and debug a workflow | Run it unattended, the same way every time |
| Pause, step, breakpoints (pause before / after a node) | Yes | **No**: ignored, with a note on stderr (nobody is there to continue) |
| Retry a node from a checkpoint | Yes, while the run's process is alive | **No**: run again, or `--resume` a stopped durable thread |
| Human input | Reply box in the Run tab | `--human file:answers.json` / `default`, else exit code `3`; `--resume` with a durable `CHECKPOINT_URL` |
| What you look at | Live log, turns, timeline, run badges, History / Compare | Log on stderr, `--events events.jsonl`, `--output result.json`, `$GITHUB_STEP_SUMMARY`, Langfuse trace |
| Checkpoints on disk | Never (they hold unscrubbed state) | Only when `CHECKPOINT_URL` is set |

This split is deliberate: pause / step / retry are **debugging tools of the IDE only**, and the runtime will not get
them. To find out why a CI run went wrong:
* read the job log: one line per node, model call and tool call, secrets hidden;
* keep `--events events.jsonl` as a build artifact for the full event stream;
* turn on Langfuse tracing: set `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY` (and `LANGFUSE_BASE_URL`) in the job,
  and every prompt, model answer and tool call is traced;
* to debug it step by step, open the same project folder in Relay with the same input, and pause, step or retry there.

## Importing existing Python

```
cargo run --release -- path/to/graph.py     # open a file at start-up
```

or click **Open** (a drop-down: **File…** or **Folder…**, both starting in the folder you opened from last, followed by up to 10 recently opened workflows by name, with the full path on hover; when there is none, the two built-in examples, **Dev pipeline** and **WeatherHelper**, are listed there, as editable copies in the `examples` folder beside the settings file), press `Ctrl/Cmd+O`, or drop a `.py` (or `.relay.json`) file on the window. There is also a
headless mode: `relay --dump file.py` prints what was understood, and `relay --export file.py` prints
the code Export would write (also for a `.relay.json` project).

The parser is a small dependency-free Python reader (`src/pysrc.rs`, `src/importer.rs`); it never
executes your code. It understands the LangGraph *builder* API:

| In the source | On the canvas |
| --- | --- |
| `StateGraph(State)` / `MessageGraph` / `Graph`, incl. `self.graph`, a builder inside a function, constants for node names | the graph (the builder with the most calls wins; others are reported) |
| `add_node("name", fn)`, `add_node(fn)`, `add_sequence([...])` | nodes (kind guessed from the name; exported docstrings `Name (AI agent)` restore it) |
| `ToolNode(...)`; a model-calling node that branches to it and is called back | *Tool node* and *Model* blocks |
| `add_edge(a, b)`, `set_entry_point`, `set_finish_point`, `START` / `END` | edges |
| `add_edge(["a", "b"], "c")` | a *Merge* node with join edges |
| `add_conditional_edges(src, router, {...})`, `set_conditional_entry_point` | a *Conditional* node; `if/elif/else` routers become editable rules, other routers (e.g. `tools_condition`) are kept as opaque rules |
| `Command[Literal[...]]`, `Command(goto=...)`, `Send(...)`, `add_node(..., destinations=...)` | **dashed** edges (decided at run time; shown, never exported) |

Files that describe their flow with a `Workflow(agents=[...], routes={...})` object are read too (Export then
writes plain LangGraph). So are modules written with LangGraph's **functional API** (`@entrypoint` / `@task`), as a
picture:
* every task becomes a node, named as LangGraph names it (`@task(name=..)` wins);
* dashed edges follow the calls, with the entrypoint's `if` branches, loops, early returns, `gather` and tasks that
  call tasks (conditions stay Python code);
* a task the entrypoint never calls appears without edges, with a note;
* Export writes a StateGraph sketch, not functional-API code, and never touches the original file.

If a file can't be opened, a dialog explains why.

What can't be mapped is listed in the *Import notes* card (top right of the canvas); nothing is
dropped silently.

### Export of an imported graph

Export patches your original source instead of regenerating it: imports, the state class, node
function bodies and helpers are kept byte for byte; only the `add_node` / `add_edge` /
`add_conditional_edges` statements are rewritten (comments sitting between them are not kept), routers you
edited are rewritten, and nodes you added get a stub function. If the builder code can't be edited in
place (a chained `StateGraph(S).add_node(...)` statement, or calls inside a loop/`if`), the original file is
kept as it is and the new graph is appended as `relay_app`. The result goes to `<name>.relay.py`; the file
you imported is never modified.

Checked against real LangGraph 1.x: the importer's edge sets equal `app.get_graph()` on the sample files in
`fixtures/` (except a `for`-loop that adds edges, which is reported), and exported files compile and produce
the same graph.

## Known gaps vs. the Figma design

* **Icons are stand-ins.** The icon SVGs could not be downloaded while building, so icons are drawn with the
  egui painter (`src/icons.rs`). Text uses the design's fonts, Inter and IBM Plex Mono (`assets/fonts`, SIL Open
  Font License). Layout, colours and metrics match the design; icons do not match pixel for pixel.

## Production builds

`build_production.sh` builds optimised, stripped binaries and packages them into `dist/`
(`relay-<version>-<platform>.zip` / `.tar.gz` and a `SHA256SUMS` file).

```
./build_production.sh                  # this machine's platform
./build_production.sh macos            # Relay.app, universal (arm64 + x86_64), ad-hoc signed, zipped
./build_production.sh linux windows    # linux-x64, linux-arm64, windows-x64, windows-arm64
./build_production.sh --install-deps all
./build_production.sh --help           # targets, options, environment
```

* **macOS** targets need a Mac. **Linux** targets are built with `cargo` on a Linux machine of the same
  architecture, otherwise with `cargo-zigbuild` (needs `zig`; glibc 2.17 floor, `LINUX_GLIBC` changes it).
  **Windows** targets are built with `cargo` on Windows, otherwise with `cargo-xwin` (MSVC; the first run
  downloads Microsoft's CRT and SDK). `WINDOWS_ABI=gnu` uses zig for `windows-x64` instead.
* `--install-deps` installs the missing Rust targets, `cargo-zigbuild`, `cargo-xwin` and `zig`
  (Homebrew or `pip install ziglang`). `--check` runs `cargo test` and clippy first; `--dry-run` prints the commands.
* `CODESIGN_IDENTITY` signs `Relay.app` with a Developer ID (hardened runtime); the default is an ad-hoc
  signature. Notarisation is not part of the script.
* A target that fails is reported at the end and the others still build; the exit status is then 1.
* Linux needs the usual desktop libraries at run time (X11 or Wayland, OpenGL, `libxkbcommon`).

## Layout

```
src/
  main.rs       window + startup
  app.rs        state, layout, shortcuts, toasts
  docs.rs       open workflows (document tabs): Doc, switch / open / close
  undo.rs       undo / redo of graph edits, one history per tab
  env.rs        environment variables: presets, what a run gets
  safefs.rs     safe reads and writes of project, library and history files
  doc_check.rs  tests that keep AGENTS.md and docs/agents/ true
  theme.rs      design tokens + text helpers
  icons.rs      painter-drawn icons
  model.rs      graph model (nodes, rules, edges, validation)
  canvas.rs     canvas, edges, ports, minimap, floating controls
  library.rs    node library panel
  inspector.rs  node inspector: per-kind configuration forms, edge inspector
  settings_view.rs  "State & tools" tab: state schema, tools, settings, code preview
  toolparams.rs     the parameter rows of a tool card (name, type, default; add, move, remove)
  settings_tab.rs   the Settings tab (gear at the right end of the tab row, `Ctrl/Cmd+,`): General, Profiles, Tool library, Team sharing, Python, Run, New workflows, Files
  share.rs / sharepage.rs   team sharing: the share file (export, parse, preview, apply) and its Settings page
  profiles.rs       profiles: the profile of a tab, the Profiles page, `.env` import
  toollib.rs / toolpage.rs / toolpkg.rs   the tool library: files, versions and states; its page and the library row of a tool card; the `relay_tools` package and Package mode
  runview.rs    run state + "Run" tab (input, live log, human replies)
  runlog.rs     the Run tab's log
  runturn.rs    model-call turns in the log
  runreport.rs  timeline, comparison and trace data
  runpanes.rs   timeline, compare and history panes
  history.rs    saved runs on disk
  scrub.rs      secret removal from run output
  rundash/      the Run viewer and activity view
  runner.rs     runs tools/relay_runner.py in a child process, streams JSON events
  venv.rs       Relay's own Python environment
  mcp.rs        MCP servers
  toolsync.rs   updating linked tools in saved workflows
  ui_kit.rs     small form widgets
  config.rs     the per-user settings file (`settings.json`, version 2: profiles with the Default one first), 0600
  interp.rs     which Python a run uses and why (a virtual environment of the project or above it, else `python3`)
  chrome.rs     project bar, tabs, status bar
  nodegen.rs    Python for nodes built here (agents, routers, tools, imports, helpers)
  tooltpl.rs    the ready-made project file tools of "+ Add tool…" (Python in tooltpl/*.py)
  export.rs     LangGraph (Python) export; patches imported source
  project.rs    *.relay.json save/load (single-file format)
  projectdir.rs project folder format (`relay.workflow.json` + text files)
  ci.rs         README, .env.example, GitHub Actions workflow and langgraph.json written around a project folder
  folder.rs     project folders in the app: New dialog, open, save, runner export, reload on outside edits
  merge.rs      three-way merge (baseline, this tab, disk) behind "Review changes…"
  runtime.rs    the runner shipped in every project folder (tools/relay_run.py)
  json.rs       dependency-free JSON reader/writer
  pysrc.rs      tolerant Python tokenizer + expression parser
  importer.rs   LangGraph builder code -> graph
  layout.rs     layered auto-layout used after an import
fixtures/       sample LangGraph files and a Relay project (authoring_demo.relay.json) used by the tests
tools/          check_langgraph.py, check_authoring.py (ground truth vs. real LangGraph), relay_run.py (standalone
                runtime), relay_runner.py (in-app runs), relay_obs_langfuse.py (Langfuse source of the Run viewer)
docs/           USER_FEATURES.md, LANGGRAPH_CAPABILITIES.md, agents/ (developer guides), design notes
```

## Swapping in the real assets

Drop the Figma SVG exports into `assets/`, add `egui_extras` (with the `svg` feature) and replace the calls
in `icons::paint` with `egui::Image` draws.
