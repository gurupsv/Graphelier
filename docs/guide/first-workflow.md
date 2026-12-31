# Your first workflow

In this tutorial you build a two-step workflow: a **Start**, an AI agent called Assistant, and an **End**. You run it
offline with the mock model, then run the saved project from a terminal. It takes about 15 minutes and needs no API key.

Before you start, [install Graphelier](install.md) and do the [first steps](first-steps.md).

## 1. Create a project

1. Press `Ctrl/Cmd+N`, or **+** in the tab row.
2. In the **New workflow** dialog, type `Hello assistant` as the name.
3. Under **Create it in**, choose a new, empty folder, for example `graphelier-tutorial` in your home folder.
4. Press **Create project folder**.

The new tab shows the canvas with **Start** and **End**. The folder now holds the workflow and its runner, so the same
workflow can run without Graphelier later.

## 2. Add an AI agent

1. Click **AI agent** in the block library on the left. The block appears in the middle of the view.
   If you can't see it, press `/` and type `AI agent`.
2. Drag from the output port of **Start** to the input port of the agent.
3. Drag from the output port of the agent to the input port of **End**.

Each arrow is a step the run follows. Graphelier checks the graph as you draw. If the status bar at the bottom reports
an issue, such as an unconnected output, click the count to see which block it is about.

## 3. Configure the agent

Select the agent. The inspector opens on the right.

1. In **Display name**, type `Assistant`.
2. Open **System prompt** and type:

   ```text
   You are a friendly assistant. Answer in one short sentence.
   ```

3. Leave **Model** empty. The agent then uses the workflow's default model, which is set under **State & tools > Workflow**.
   You don't need a key for this tutorial, because the mock model is used.

The answer of the agent is written to the state key **Write final answer to state key**. Graphelier sets this key when you
add the block, from the block's identifier, so the key for this tutorial is `ai_agent_1_output`. Renaming the block does
not change it. Keep the key as shown, because the commands below use it.

## 4. Run it with the mock model

1. Check that the switch beside the run button says **Mock**.
2. Press **Run workflow** (`Ctrl/Cmd+Enter`), or type a question in the chat on the **Run** tab and press Send.
3. The run log shows a row for **Assistant**. Open the row to see its prompt and the model's reply.
4. The chat shows the final answer. With the mock model it starts with `[mock …]`.

The mock model is offline: it returns a fixed reply, so the workflow always finishes without keys or network access.

## 5. Save

Press `Ctrl/Cmd+S`. Graphelier writes the workflow into the project folder. Your project now contains:

- `graphelier.workflow.json`: the workflow, with its settings and arrows.
- `graphelier.layout.json`: where the blocks sit on the canvas.
- `runner/graphelier_run.py`: the runner, which runs the workflow without Graphelier.

A long or multi-line prompt would be saved in its own file under `prompts/`. Your one-line system prompt stays in the
workflow file.

The full list is in [Project files](../reference/project-files.md).

## 6. Run the project from a terminal

Open a terminal in the project folder and activate a virtual environment that has the packages. If you let Graphelier
create one in [first steps](first-steps.md), that is:

```bash
. ~/.graphelier/venv/bin/activate
```

If you made your own, activate that one. Then run:

```bash
python runner/graphelier_run.py validate graphelier.workflow.json --mock
python runner/graphelier_run.py run graphelier.workflow.json --mock
```

The first command prints a summary and exits with code `0`. The second prints the final state as JSON. It contains
`"ai_agent_1_output"`, whose value starts with `[mock`. The text after the marker can differ from what the window showed:
the window and the terminal label the mock model differently. The log goes to the terminal's error stream.

You have now built a workflow, run it, and run it outside Graphelier.

## Next steps

- Add a real model: [Settings, profiles and Python](settings.md#environment-variables) explains where API keys go.
- Add a second agent, or a condition that chooses between two paths: [Building workflows](building-workflows.md).
- Try a built-in example with more steps: the **Dev pipeline** in the repository's `workflows/` folder.
- Read what a run shows you: [Running and debugging](running.md).
