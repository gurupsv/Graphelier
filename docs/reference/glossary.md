# Glossary

Terms as Graphelier uses them. Words in *italics* are the labels you see in the app.

**Agent** — A block with its own model and loop. It reads the state, calls tools, and writes an answer to a state key.
See [AI agent](../guide/building-workflows.md#ai-agent).

**Approval (ask first)** — A tool or MCP server that waits for your answer before each call runs. See
[Approving tool calls](../guide/building-workflows.md#approving-tool-calls).

**Arrow (edge)** — A connection between two blocks. The run follows it. A line that is dashed is decided at run time.

**Block (node)** — A step on the canvas, such as an agent, a tool or a condition. See [Block types](block-types.md).

**Checkpoint** — A saved copy of the state at one step of a run. Graphelier keeps checkpoints in memory. The runner
writes them to disk only when a checkpoint address is set. See
[Checkpoints that survive a restart](../guide/projects.md#checkpoints-that-survive-a-restart).

**Conditional** — A block that chooses one of several paths, by Python rules or by asking a model. See
[Conditional: choosing a path](../guide/building-workflows.md#conditional-choosing-a-path).

**Export** — Writes a workflow out as a project folder with a runner, or as a Python module. An imported `.py` file is
never changed; the export is a new file. See [Exporting Python](../guide/projects.md#exporting-python).

**Environment** — The variables a workflow and its runs read: API keys, model names and limits. Stored in
**State & tools > Environment** and in your profiles. See [Environment variables](environment.md).

**Guardrail** — A rule that keeps personal data from the model, and can stop a run. See
[Guardrails](../guide/building-workflows.md#guardrails).

**Handoff (*Can hand off to*)** — An agent passes the run to another block. The receiving block runs next, with the task
the agent wrote.

**Human input** — A block that pauses the run and asks a question. See
[Human input in unattended runs](../guide/projects.md#human-input-in-unattended-runs).

**Interrupt** — The pause that Human input and *ask first* use. A run waits for an answer.

**Live** — The switch that makes runs call real models with your keys. The opposite of **Mock**.

**Merge** — A block that joins parallel paths.

**MCP server** — A source of tools from outside Graphelier, using the Model Context Protocol. See
[MCP servers](../guide/tools.md#mcp-servers).

**Mock** — The switch that makes runs use an offline fake model. It needs no key and no network. The default.

**Model** — A block that makes one model call, or the model that an agent uses. Written as `provider:model`, for example
`anthropic:claude-sonnet-5-5`.

**Profile** — A set of variable values for local runs, such as one per provider. Each tab runs with the profile chosen
under **Runs with**. See [Profiles](../guide/settings.md#profiles).

**Project folder** — A workflow saved as plain files in its own folder. See [Project files](project-files.md).

**Reducer** — The rule that says how repeated writes to one state key combine, such as a list that each node appends to.
See [Workflow state](../guide/building-workflows.md#workflow-state).

**Retry** — Runs a node again from the state saved just before it, in the app. The run's process must still be alive.

**Run** — One execution of a workflow, with its log, its final state and its entry in the history.

**Run viewer** — The overview of one run, current or saved: its steps, calls and context size. Open it with
`Ctrl/Cmd+Shift+R`. See [Run viewer and activity](../guide/running.md#run-viewer-and-activity).

**Runner** — `runner/graphelier_run.py`, a single file in every project folder that runs the workflow without Graphelier.
See [Runner: commands and options](runner.md).

**Secret** — A variable whose value is masked and kept out of project files, exported code and logs. Mark one with the
**secret** option. See [Safety and privacy](../guide/safety.md).

**State** — The values a run carries from block to block, stored under named keys. See
[Workflow state](../guide/building-workflows.md#workflow-state).

**State key** — The name of one value in the state, such as `ai_agent_1_output`.

**Step** — One block's turn in a run. *Step* in the run controls runs one step and waits again.

**Subgraph** — A block that runs another workflow as one step. See [Subgraph](../guide/building-workflows.md#subgraph).

**Tool** — A function an agent can call. Written in Python in **Tool** blocks and tool files, or provided by an MCP
server or the ready-made tools. See [Tools](../guide/tools.md).

**Tool library** — The shared list of tools you can reuse in several workflows. See [Tool library](../guide/tools.md#tool-library).

**Trace** — A record of a run's prompts, answers and tool calls, sent to Langfuse or LangSmith when they are on. See
[Tracing](../guide/running.md#tracing).
