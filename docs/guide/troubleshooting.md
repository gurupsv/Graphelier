# Troubleshooting and FAQ

Find what you see below, and follow the fix. Messages are quoted as Graphelier or the runner prints them. If your message
is not here, search this page for a word from it.

## A workflow won't start or won't check

| What you see | Cause | Fix |
| --- | --- | --- |
| The status bar says a block **has an unconnected output** | A block's output has no arrow. | Drag an arrow from that output to the next block, or to **End**. |
| A block **can't be reached from Start** | No arrow leads to it from **Start**, and no handoff does either. | Connect it, or delete it if you don't need it. |
| A run fails with `ModuleNotFoundError: No module named 'langchain_core'` (or `langgraph`, or a provider package) | The Python the run uses does not have the packages. | Do [step 3 of First steps](first-steps.md#3-set-up-the-virtual-environment). **The open workflow would run with**, on **Settings > Python**, shows which Python is used. |
| `… is older than Python 3.11` when you create the environment | The Python it was to be made with is too old. | Install a newer Python, and type its full path in **Python to create it with**. |
| `The environment in … uses a Python older than 3.11` | An earlier version made the environment with an old Python. | Delete `~/.graphelier/venv` and create it again. |
| `couldn't start` followed by a Python's name | That interpreter does not exist, or cannot be run. | Choose another in **Settings > Python**, or type one in the Run options. |
| `validate` reports **needs runtime N or newer (this runner: M)**, or **runtime N (this runner: M)** from an older runner | Nothing is wrong. N is the oldest runner the project works with, and M is the runner you have. | Nothing to do. |
| The runner says `this project needs runtime N, this runner is runtime M` and stops | The runner is too old to run the project. | Choose **Export > Save and update runner** in Graphelier, or copy the newer `runner/graphelier_run.py` into the project. |

## A run fails or stops

| What you see | Cause | Fix |
| --- | --- | --- |
| The run stops with **exit code 3** | A Human input block or a tool marked **ask first** is waiting for an answer, and nobody gave one. | In the app, answer in the Run tab. From the terminal, pass `--human file:answers.json` or `--human default`. See [Human input in unattended runs](projects.md#human-input-in-unattended-runs). |
| The run stops with **exit code 4** | The `--timeout` you set ran out. | Raise the timeout, or find the step that takes long. The run log shows the time each step took. |
| `OPENAI_BASE_URL: … can't be reached` in the log | Nothing answered at the address of your OpenAI-compatible server when the run started. Calls to such a server can wait for minutes before they fail. | Stop the run. Check the address, and that the server is running. |
| `Langfuse tracing is off for this run: … can't be reached` | The Langfuse address did not answer. The run continues without tracing. | Check the address, or turn tracing off. |
| A model call fails in the middle of an answer | A server error or a dropped connection. | Graphelier sends the call again, waiting 5, 20 and then 60 seconds. Each failure is shown in the log. |
| A call hangs and then fails with `TimeoutError` | The step has a timeout in its reliability settings. | Raise the timeout, or check the call. See [Reliability settings](building-workflows.md#reliability-settings-any-block). |
| A Subgraph is refused | Its folder is missing, or it leads back to the workflow that uses it. | Check the path, and remove the loop. |
| Retry is not available for a run | The run's Python process has ended. Retry needs it to stay alive, until you start another run, open a saved run or close the tab. | Run the workflow again. |
| Pause and Retry are not available | They are turned off in the environment. | See the [environment reference](../reference/environment.md#graphelier-and-its-runner). |

## Keys and models

| What you see | Cause | Fix |
| --- | --- | --- |
| A real run says a key is missing, or the model call is rejected | The key is not set in the profile you run with. | Add the key in **Settings > Profiles**, and check that **Runs with** names that profile. |
| A Live run fails, but Mock works | The network, the key, or the model name is wrong. | Check the key and the model name first. Run once with **Mock** to confirm the workflow itself is fine. |
| OpenAI answers `Image URLs are only allowed for messages with role 'user'` | One of your tools returns a picture. OpenAI takes pictures from tools only through its Responses API. | In Graphelier, turn on *Use Responses API* (Run options). For an exported Python file, set the node's *Provider arguments* to `{"use_responses_api": true}`; for a project's own runner, that or `GRAPHLR_OPENAI_RESPONSES=1`. |
| A custom server answers `Invalid tool_choice type: 'object'` | The server cannot be told to call one tool by name (seen with an LM Studio style server). | Set *Tool choice* to `required` and give the agent only that tool. |
| `required` or *Parallel tool calls* off has no effect on a custom server | Some OpenAI-compatible servers accept these settings without following them. A model that ignores `required` may also write a very long answer. | Ask for the tool in the prompt, and set a longest answer (`LLM_MAX_TOKENS`). |
| Token figures show 0 for a custom server | LangChain does not ask some OpenAI-compatible servers for token usage while streaming. | Turn live text off as described in [Live text](running.md#following-a-run). |
| A Postgres checkpoint fails | The `langgraph-checkpoint-postgres` and `psycopg[binary]` packages are missing. The message says which. | Install the packages it names. With Graphelier's environment, use `~/.graphelier/venv/bin/python -m pip install …`. |
| `pip install langgraph-checkpoint-sqlite` is printed | A SQLite checkpoint or cache address needs its package. | Run the command in the Python of the run. With Graphelier's environment, use `~/.graphelier/venv/bin/python -m pip install …`. |

## Files and saving

| What you see | Cause | Fix |
| --- | --- | --- |
| **… changed outside Graphelier** | Another program, or you in an editor, changed the project folder or the `.graphelier.json` file while the workflow was open. | Choose **Review changes…** (not offered for a tab imported from Python), **Reload from disk** or **Keep my changes**. See [Editing files outside Graphelier](projects.md#editing-files-outside-graphelier). |
| **Save** asks a question and does not write | A file on disk changed, or could not be read. Graphelier will not write over it without asking. | Answer the question. Compare the versions with **Review changes…** first. |
| **Convert to the new file names** is missing from the menu | The project already has the new names, or it was not opened as a folder. | Nothing to do. See [Converting an old project](projects.md#converting-an-old-project). |
| A project's CI job uses old names | The project was made under the old name. | Convert it, then change the CI file yourself. |
| Quitting from the Dock closes the window without asking about unsaved changes | macOS ends the app without a close request. Closing the window or pressing `Cmd+Q` does ask. | Save before you quit from the Dock. |

## FAQ

**Do I need an API key?**
No, to build workflows and to run them with the **Mock** switch on. You need one for a **Live** run with a hosted model.
See [Settings, profiles and Python](settings.md#environment-variables).

**Does Graphelier send my code anywhere?**
Only what an agent reads, and what it writes into a prompt, goes to the model provider you chose. Tracing sends prompts and
answers to Langfuse or LangSmith, if you turn it on. See [Safety and privacy](safety.md).

**Can I edit the project files in my own editor?**
Yes. Graphelier notices a change within a second and asks what to do if the tab has unsaved changes. See
[Editing files outside Graphelier](projects.md#editing-files-outside-graphelier).

**Will the exported Python work without Graphelier?**
Yes. A Python module exported with **Export > Python module (.py)** does not depend on Graphelier. It needs LangGraph,
LangChain, the provider package and any tool package it names. A project folder works the same way through its runner.
Check it with the mock model first.

**What happens to my original LangGraph file?**
Nothing. Graphelier writes the exported code to a new file, named `<name>.graphelier.py`, next to the original. If you
edited nothing that reaches the code, that file is an exact copy. Where you did edit, Export patches your source instead
of regenerating it: see [Exporting an imported graph](import-export.md#exporting-an-imported-graph). Anything Graphelier
cannot map is listed in the **Import notes** card on the canvas.

**Why does an old project show a runtime message?**
If the message says to update the runner, the runner in the project is from an older version. Choose **Export > Save and update runner**. The workflow itself is not
changed.

**Is Windows supported?**
It can be built, but it has not been tested. macOS is the main platform. See [Install](install.md).

**Where are my settings?**
In `~/.graphelier`. See [Settings, profiles and Python](settings.md#where-graphelier-keeps-its-files).

**Can I undo a change?**
Undo and redo (`Ctrl/Cmd+Z`, `Ctrl/Cmd+Shift+Z`) work on the graph only. They do not cover the run, the settings, the profiles
or the tool library, and are not saved with the project.

**What should I include when I report a problem?**
The exact message, the steps that lead to it, and what you expected. Check the [release notes](../../CHANGELOG.md) for
changes first. Remove keys and personal data from anything you share, including run logs.
