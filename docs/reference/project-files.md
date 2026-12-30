# Project files

A project is a folder of plain text files. Graphelier writes them, and you can edit them in any editor, commit them to git,
and run them without Graphelier. This page lists what each file is for. For how to save, export and run a project, see
[Projects, export and CI](../guide/projects.md).

## Files of a project folder

| Path | What it is | Written by | Read by |
| --- | --- | --- | --- |
| `graphelier.workflow.json` | The workflow: settings, state, tools, nodes and edges. Nodes are addressed by name. | Save | Graphelier and the runner |
| `graphelier.layout.json` | Block positions on the canvas only. The runner never reads it. | Save | Graphelier |
| `graphelier.workflow.schema.json` | A JSON Schema, so editors can check `graphelier.workflow.json`. Graphelier does not read it back. | Save | Your editor |
| `prompts/<node>.system.md`, `.prompt.md`, `.router.md`, `.question.md` | Long or multi-line prompts of a node: the system prompt, the message, the router's prompt and a Human input question. | Save | Graphelier and the runner |
| `notes/<node>.md` | The notes of a node. | Save | Graphelier and the runner |
| `nodes/<node>.py` | The Python body of a Tool block. | Save | Graphelier and the runner |
| `tools/<name>.py` | The Python body of a workflow tool. The signature stays in the definition. | Save | Graphelier and the runner |
| `runner/graphelier_run.py` | The runner: a single file that runs the workflow without Graphelier. | New project, or Export > Save and update runner | The runner |
| `runner/requirements.txt` | The Python packages the workflow needs. Starts from Graphelier's default list. An existing file keeps your lines; packages from that list that it does not name are added. | New project, or Export > Runner project | `pip install -r` |
| `README.md` | A short guide to the folder. Written once for a new folder, then yours. | New project | You |
| `.env.example` | The names of the variables the workflow uses, without values. Written once. | New project | You, to make your own `.env` |
| `.gitignore` | Keeps `.env`, the run history, the virtual environment and caches out of git. Written once. | New project | git |
| `.graphelier/runs/` | The last 30 saved runs. A hidden folder that ignores itself in git. | The app, after each run | Graphelier |

Save writes the workflow and its files, but not the runner. The runner is written when you create the project folder, or
when you choose **Export > Save and update runner**.

Prompts, notes and code are kept in their own files only when they are long or span several lines. Short values stay in
`graphelier.workflow.json`. Graphelier writes the same order every time, so a change to one block changes only its own part.

## Optional files

| Path | Written when |
| --- | --- |
| `.github/workflows/<name>.yml` | You tick **GitHub Actions workflow** in the New dialog, or choose **Export > Add GitHub Actions workflow**. An existing file is never overwritten. See [GitHub Actions](../guide/projects.md#github-actions). |
| `langgraph.json` | You choose **Export > Add langgraph.json**, for `langgraph dev`. An existing file is kept. See [Serving with LangGraph Server](../guide/projects.md#serving-with-langgraph-server). |

## Single-file workflows

An older workflow saved as one file, `<name>.graphelier.json`, still opens and saves as that one file. Use
**Export > Runner project (folder)** or `graphlr --export-project` to turn it into a project folder.

## Imported Python

A LangGraph `.py` file opened in Graphelier is not a project. Export writes a new file next to it, named
`<name>.graphelier.py`. The original file is never changed. See [Importing and exporting Python](../guide/import-export.md).

## Never in these files

- Secret values. Keys and tokens stay in `~/.graphelier/settings.json` or in your environment. Only names appear in
  project files. See [Safety](../guide/safety.md).
- Checkpoints of unscrubbed state. Graphelier keeps those in memory unless you set a checkpoint address.
