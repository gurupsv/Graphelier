# Weather based Travel Planner

A workflow made with Graphelier, kept as plain files. Nothing here needs Graphelier to run; Graphelier is the editor.

## Run it

```bash
python -m venv .venv && . .venv/bin/activate
pip install -r runner/requirements.txt

python runner/graphelier_run.py validate graphelier.workflow.json --mock     # check the definition, no keys needed
python runner/graphelier_run.py run graphelier.workflow.json --mock          # run with an offline fake model

cp .env.example .env                                  # fill in the keys, then load them into your shell
python runner/graphelier_run.py run graphelier.workflow.json --set input="your text"
python runner/graphelier_run.py graph graphelier.workflow.json                 # the graph as a Mermaid diagram
```

The workflow file is always the first argument after the command. The final state is printed as JSON (or written with `--output`), the log goes to stderr.

Exit codes: `0` finished, `1` the workflow failed, `2` bad definition or usage, `3` a human answer is needed, `4` timeout.
A human-input node stops the run with `3` unless you pass `--human file:answers.json` (`{"<node name>": "answer"}`) or `--human default`.

## Environment

Everything the workflow needs comes from the environment of the process that starts it; nothing is written into these files. See `.env.example`.

- Secrets (keys, tokens): `ANTHROPIC_API_KEY`
- Other variables without a value here: none

## What is in the folder

| Path | What it is |
| --- | --- |
| `graphelier.workflow.json` | the workflow: settings, state, tools, nodes, edges |
| `graphelier.layout.json` | where nodes sit on the canvas (the runner ignores it) |
| `prompts/`, `notes/`, `nodes/`, `tools/` | prompts, notes and Python code of the nodes and tools, one file each |
| `runner/graphelier_run.py` | the runner, one file; replace it with Graphelier's *Export > Save and update runner* |
| `runner/requirements.txt` | Python packages for the models in use |
| `.env.example` | the variable names, no values for secrets |

Edit any of them in your editor and open the folder in Graphelier again (Graphelier also notices changes while it is open). `graphelier.workflow.json` has a JSON Schema (`graphelier.workflow.schema.json`) for editor completion.

## In CI

`.github/workflows/weather_based_travel_planner.yml` (when it was generated) has a `smoke` job that validates and runs the workflow with the mock model and no secrets, and a manually started `run` job that gets the secrets above from the repository settings (*Settings > Secrets and variables > Actions*) and passes the text you type to the run through an environment variable.

## Investigating a run

`graphelier_run.py` runs unattended: it has no pause, step or retry, and it ignores breakpoints (with a note on stderr). To see what a run did, read the job log (one line per node, model call and tool call; secrets hidden), keep the file written by `--events events.jsonl`, or set `LANGFUSE_PUBLIC_KEY` / `LANGFUSE_SECRET_KEY` to trace every prompt and tool call in Langfuse. To debug step by step, open this folder in Graphelier with the same input.

## Trust

The definition contains code that is executed (tool bodies, Tool-node code, router conditions): treat this folder like any Python repository. Do not give secrets to jobs triggered by pull requests from forks.
