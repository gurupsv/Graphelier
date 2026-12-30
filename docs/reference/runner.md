# Runner: commands and options

The runner is `runner/graphelier_run.py`, a single file in every project folder. It runs a workflow without Graphelier.
For how to use it, see [Running without Graphelier](../guide/projects.md#running-without-graphelier). For when to use it
instead of the app, see [How Graphelier and the runner fit together](../guide/how-it-works.md).

## Commands

| Command | What it does |
| --- | --- |
| `run` | Runs the workflow. The final state is printed as JSON; the log goes to stderr. |
| `validate` | Checks the definition. |
| `graph` | Prints the graph as a Mermaid diagram. |

## Options of `run`

| Option | What it does |
| --- | --- |
| `--mock` | Uses an offline fake model. Without it, real models are called. |
| `--set KEY=VALUE` | Sets one state key (repeatable). |
| `--input JSON`, `--input-file FILE` | Sets the initial state. |
| `--output FILE` | Writes the final state to a file. |
| `--events FILE` | Writes every event as a JSON line. |
| `--timeout SECONDS` | Stops with exit code 4 after this long. |
| `--recursion-limit N` | Most steps a run may take. Default: the workflow's own setting. |
| `--quiet` | Logs only failures. |
| `--human ANSWERS` | Answers Human input blocks: `fail` (the default), `default` or `file:answers.json`. See [Human input in unattended runs](../guide/projects.md#human-input-in-unattended-runs). |
| `--thread-id ID`, `--resume` | Continue a stopped run from its saved checkpoint. See [Checkpoints](../guide/projects.md#checkpoints-that-survive-a-restart). |

`validate` accepts `--mock`. `graph` accepts `--format mermaid` (the default) or `--format json`.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Finished |
| `1` | The workflow failed |
| `2` | Bad definition or usage |
| `3` | A human answer is needed |
| `4` | Timeout |

## Log length

Runs log 600 characters of each text unless the environment variable `GRAPHLR_EVENT_CHARS` says otherwise (0 means
everything). See [Environment variables](environment.md#graphelier-and-its-runner).
