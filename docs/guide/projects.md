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
| `runner/requirements.txt` | The Python packages the workflow needs. Starts from Graphelier's default list. An existing file keeps your lines; packages from that list that it does not name are added. |
| `README.md`, `.env.example`, `.gitignore` | Written once for a new folder, then yours. `.env.example` holds names only. |

A project made before the rename keeps its old file names, so its CI commands stay the same. See
[Upgrading from the earlier name](upgrading.md#what-keeps-working).

Older single `.graphelier.json` files still open and save as that one file.

**Export > Save and update runner** replaces the runner with the one your version of Graphelier carries.

## Converting an old project

A project made under the old name keeps working, and can be given the new file names. The steps are in
[Upgrading from the earlier name](upgrading.md#converting-an-old-project).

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

A workflow opened from a single `.graphelier.json` file is watched the same way. **Review changes…** shows it in parts, as
a project folder would hold it, so that a prompt or a tool's code is compared line by line. If the file changed and
Graphelier has not loaded it yet, **Save** does not write over it: a tab without unsaved changes reloads, any other asks.
A tab imported from Python does not reload by itself, because that would drop its link to the source; it asks when you
save, without **Review changes…**.

## Running without Graphelier

In the project folder, make a virtual environment with Python 3.11 or newer and activate it. On Windows, activate it with
`.venv\Scripts\activate`.

```bash
python3 -m venv .venv
. .venv/bin/activate
```

While it is active, `python` and `pip` mean that environment's. Install the project's packages, then run it:

```bash
pip install -r runner/requirements.txt
python runner/graphelier_run.py run graphelier.workflow.json --mock
```

Drop `--mock` to call real models. Every variable the workflow needs comes from the environment.

The runner has three commands: `run` runs the workflow, `validate` checks the definition and `graph` prints the graph as
a Mermaid diagram. Its options and exit codes are in [Runner: commands and options](../reference/runner.md). A run exits
with `3` when it needs a human answer, which the next section covers.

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

A Postgres address holds a password, so mark the variable secret. Tested against PostgreSQL 18 with `langgraph-checkpoint-postgres` 3.3.1 and `psycopg` 3.3.11: the resume test passes against it (see [Developing](../agents/running.md)).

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

*Export > Add langgraph.json* adds the file LangGraph's own server reads, with a `.dockerignore`. It needs Python 3.11 or
newer. `langgraph dev` and `langgraph build` (LangGraph CLI 0.5.2, Docker) were both run on a generated project: the built
image loads the graph.

> [!IMPORTANT]
> **Starting a built image needs a LangGraph license**: a `LANGSMITH_API_KEY` for an account with LangGraph Cloud access,
> or `LANGGRAPH_CLOUD_LICENSE_KEY`. Without one the image stops at start-up. `langgraph dev` needs no key.
>
> **No authentication is set up.** Anyone who can reach the server can run the graph. Keep it on your own computer, or add
> authentication (LangGraph's `auth` setting) before you expose it.
>
> **Persistence belongs to the server.** It keeps threads and checkpoints itself, so `CHECKPOINT_URL` does not apply there.

The image is built from the whole project folder, except what `.dockerignore` names: `.env`, `.env.*`, saved runs
(`.graphelier/`, `.relay/`) and `.github/`. Projects made before this change have the old `langgraph.json`, which a build
cannot load: delete that file and use **Export > Add langgraph.json** again.

With that environment active:

```bash
pip install -U "langgraph-cli[inmem]"
```

Copy `.env.example` to `.env`, then run this in the project folder:

```bash
langgraph dev
```

The server brings its own persistence.

## Command line

The `graphlr` commands for projects, files and settings are listed in [Command line](../reference/command-line.md).
