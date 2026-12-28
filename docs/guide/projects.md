# Projects, export and CI

How a workflow is stored, and how to run it without Graphelier.

- [The project folder](#the-project-folder)
- [Converting an old project](#converting-an-old-project)
- [Editing files outside Graphelier](#editing-files-outside-graphelier)
- [Running without Graphelier](#running-without-graphelier)
- [Human input in unattended runs](#human-input-in-unattended-runs)
- [Checkpoints that survive a restart](#checkpoints-that-survive-a-restart)
- [Exporting Python](#exporting-python)
- [GitHub Actions](#github-actions)
- [Serving with LangGraph Server](#serving-with-langgraph-server)
- [Command line](#command-line)

> [!IMPORTANT]
> A workflow contains Python code, and running it executes that code. Treat a project you did not write like any other
> code you download: read it first.

## The project folder

**Save** (`Ctrl/Cmd+S`) writes the workflow into its folder as plain files that work well in git.

| Path | What it is |
| --- | --- |
| `graphelier.workflow.json` | The workflow: settings, state, tools, nodes and edges. Nodes are addressed by name. |
| `graphelier.layout.json` | Block positions only. |
| `prompts/`, `nodes/`, `tools/` | Prompts, notes and Python code, one file each. |
| `runner/graphelier_run.py` | A single-file runner that needs no Graphelier. |
| `runner/requirements.txt` | The Python packages the workflow needs. Written only when missing. |
| `README.md`, `.env.example`, `.gitignore` | Written once for a new folder, then yours. `.env.example` holds names only. |

A project made before these names keeps the ones it has (`relay.workflow.json`, `relay.layout.json`, `runner/relay_run.py`), so
its CI commands stay the same. Use those names wherever this page shows the new ones.

Older single `.graphelier.json` files still open and save as that one file.

**Export > Save and update runner** replaces the runner with the one your version of Graphelier carries.

## Converting an old project

A project made when Graphelier was called Relay keeps working with its old file names. To give it the new ones, choose
*Export > Convert to the new file names…*, or run:

```bash
grelay --convert-project DIR
```

This only shows what would change. Add `--yes` to convert.

- Four files are replaced: the definition, the layout, the schema and the runner, which is updated to the current version.
  Everything else stays as it is, including the run history.
- Files of yours that name the old ones, such as a CI workflow, `runner/graph.py` or the README, are listed with line numbers.
  **Change them yourself**, or the commands in them stop working. The search covers the project folder and, in its git
  repository, the top folder, `.github/workflows` and `.circleci`.
- A project that runs this one as a subgraph needs its own runner updated (*Export > Save and update runner*).
- Nothing is converted while the workflow has unsaved changes, or when a file with a new name is already there.

There is no way back in Graphelier: commit or copy the folder first.

## Editing files outside Graphelier

Edit any of these files in your own editor. Graphelier notices within a second and reloads them. If the tab has unsaved
changes, it asks:

- **Review changes…** shows the differences side by side, your tab on the left and the disk on the right. Changes only one
  side made are already taken; where both changed the same place, you choose. Press **Apply**. Nothing is written until you
  save.
- **Reload from disk** takes everything from the disk.
- **Keep my changes** keeps your version. The next **Save** writes it over the disk.

If a file cannot be loaded, for example because an edit is half finished, Graphelier says so and keeps the open version.
**Save** then asks the same question instead of writing over the file.

A workflow opened from a single `.graphelier.json` file is watched the same way, without **Review changes…**. If the file
changed and Graphelier has not loaded it yet, **Save** does not write over it: a tab without unsaved changes reloads, any
other asks. A tab imported from Python does not reload by itself, because that would drop its link to the source; it asks
when you save.

## Running without Graphelier

In the project folder:

```bash
pip install -r runner/requirements.txt
```

```bash
python runner/graphelier_run.py run graphelier.workflow.json --mock
```

Drop `--mock` to call real models. Every variable the workflow needs comes from the environment.

| Command | What it does |
| --- | --- |
| `run` | Runs the workflow. The final state is printed as JSON; the log goes to stderr. |
| `validate` | Checks the definition. |
| `graph` | Prints the graph as a Mermaid diagram. |

Useful options of `run`:

| Option | What it does |
| --- | --- |
| `--set KEY=VALUE` | Sets one state key (repeatable). |
| `--input JSON`, `--input-file FILE` | Sets the initial state. |
| `--output FILE` | Writes the final state to a file. |
| `--events FILE` | Writes every event as a JSON line. |
| `--timeout SECONDS` | Stops with exit code 4 after this long. |
| `--human ANSWERS` | Answers Human input blocks (next section). |

| Exit code | Meaning |
| --- | --- |
| `0` | Finished |
| `1` | The workflow failed |
| `2` | Bad definition or usage |
| `3` | A human answer is needed |
| `4` | Timeout |

These runs log 600 characters of each text unless `GRELAY_EVENT_CHARS` says otherwise (0 = everything).

## Human input in unattended runs

A Human input block, or a tool marked *ask first*, stops the run with exit code 3 unless you answer in advance:

- `--human file:answers.json` reads answers from a file, by node name: `{"<node name>": "yes"}`.
- `--human default` gives empty answers and rejects tool calls.

## Checkpoints that survive a restart

Set `CHECKPOINT_URL` to finish a stopped run later, from another process.

| Value | Needs |
| --- | --- |
| `sqlite:PATH`, or a path ending in `.db` | `langgraph-checkpoint-sqlite` (listed in the project's `requirements.txt`; install it yourself for an exported `.py`) |
| `postgresql://...` | `pip install langgraph-checkpoint-postgres "psycopg[binary]"` |
| `memory`, or unset | Nothing. Checkpoints stay in memory. |

A Postgres address holds a password, so mark the variable secret. **Postgres support has not been tested yet.**

The run prints its thread id, a new one each time unless you pass `--thread-id`. To continue:

```bash
python runner/graphelier_run.py run graphelier.workflow.json --thread-id ID --resume --human file:answers.json
```

An exported Python module reads the same variable and takes a thread id as its second argument. Runs started in Graphelier
ignore it.

## Exporting Python

For a workflow built in Graphelier, **Export** offers:

- **Runner project (folder)** or **Save and update runner**: the project folder above.
- **Python module (.py)**: a LangGraph module that does not depend on Graphelier.

Exporting a workflow you imported from Python works differently: see
[Importing and exporting Python](import-export.md#exporting-an-imported-graph).

## GitHub Actions

The New dialog, or *Export > Add GitHub Actions workflow*, writes `.github/workflows/<name>.yml` at the repository root.
An existing file is never overwritten.

- The `smoke` job validates and runs the workflow with the mock model and no secrets, so it is safe on pull requests.
- The `run` job is started by hand. It receives the repository secrets and variables the workflow names, and the text you
  type, passed as an environment variable.

## Serving with LangGraph Server

> [!CAUTION]
> This path has not been tested yet, neither `langgraph dev` nor `langgraph build`. A built image may also leave out
> `graphelier.workflow.json`, which sits outside `runner/`.

*Export > Add langgraph.json* adds the file LangGraph's own server reads. It needs Python 3.11 or newer.

```bash
pip install -U "langgraph-cli[inmem]"
```

Copy `.env.example` to `.env`, then run this in the project folder:

```bash
langgraph dev
```

The server brings its own persistence.

## Command line

| Command | What it does |
| --- | --- |
| `grelay FILE` | Opens a `.py` or `.graphelier.json` file. |
| `grelay --dump file.py` | Prints what the importer understood. |
| `grelay --export FILE` | Prints the Python that Export would write, for a `.py`, a `.graphelier.json` or a project folder. |
| `grelay --export-project file.graphelier.json DIR` | Turns a single-file workflow into a project folder. |
| `grelay --validate-project DIR` | Checks a project folder. |
| `grelay --convert-project DIR` | Shows what [converting an old project](#converting-an-old-project) would change. `--yes` converts it. |
| `grelay --check-tools`, `grelay --update-tools` | Finds or updates outdated tools: see [Tool library](tools.md#tool-library). |
| `grelay --show-settings` | Prints the settings without secret values. |

From source, put `cargo run --release --` in place of `grelay`.
