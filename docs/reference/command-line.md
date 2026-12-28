# Command line

The `grelay` command opens Graphelier, and runs the import, export and check tools without the window.

| Command | What it does |
| --- | --- |
| `grelay` | Opens Graphelier. |
| `grelay --version` | Prints the version of Graphelier (`-V` works too). A workflow's own version is a different thing: see [Name and version](../guide/building-workflows.md#name-and-version). |
| `grelay FILE` | Opens a `.py` or `.graphelier.json` file. |
| `grelay --dump file.py` | Prints what the importer understood. |
| `grelay --export FILE` | Prints the Python that Export would write, for a `.py`, a `.graphelier.json` or a project folder. |
| `grelay --export-project file.graphelier.json DIR` | Turns a single-file workflow into a project folder. |
| `grelay --validate-project DIR` | Checks a project folder. |
| `grelay --convert-project DIR` | Shows what [converting an old project](../guide/projects.md#converting-an-old-project) would change. `--yes` converts it. |
| `grelay --check-tools`, `grelay --update-tools` | Finds or updates outdated tools: see [Tool library](../guide/tools.md#tool-library). |
| `grelay --show-settings` | Prints the settings without secret values. |

The runner in a project folder has its own commands: see [Runner: commands and options](runner.md).

If `grelay` is not installed yet, build Graphelier from the source folder first. The
[Quick start in the README](../../README.md#quick-start) shows how.
